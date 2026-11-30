//! TDK serves MPEG Layer III in `.wav` responses. Only bounded PCM goes to native players.

use std::io::Cursor;

use symphonia::core::formats::{TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;

use super::{audio_url, read_limited, request};

const MAX_INPUT: u64 = 2 << 20;
const MAX_SECONDS: usize = 15;
const TOO_LONG: &str = "audio exceeds the duration limit";

/// What the bytes are, whatever the URL or `Content-Type` said: TDK serves MP3 under `.wav` and
/// `audio/wav`.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Wav,
    Mp3,
    Unknown,
}

fn sniff(bytes: &[u8]) -> Kind {
    if bytes.starts_with(b"RIFF") {
        Kind::Wav
    } else if bytes.starts_with(b"ID3")
        || (bytes.len() > 1 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0)
    {
        Kind::Mp3
    } else {
        Kind::Unknown
    }
}

/// Plays a code of the special dictionaries (asked with their site's headers).
pub fn play(code: &str) -> Result<(), String> {
    play_with(code, request)
}

/// Plays a code of the Güncel Türkçe Sözlük (asked with sozluk.gov.tr's headers).
pub fn play_gts(code: &str) -> Result<(), String> {
    play_with(code, crate::dict::request)
}

fn play_with(code: &str, ask: fn(&str) -> ureq::Request) -> Result<(), String> {
    let url = audio_url(code).ok_or("invalid audio code")?;
    let reply = ask(&url).call().map_err(|e| e.to_string())?;
    let bytes = read_limited(reply.into_reader(), MAX_INPUT)?;
    play_wav(&playback_wav(bytes)?)
}

fn playback_wav(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if bytes.len() as u64 > MAX_INPUT {
        return Err("audio exceeds the size limit".into());
    }
    match sniff(&bytes) {
        Kind::Wav => {
            check_pcm_wav(&bytes)?;
            Ok(bytes)
        }
        Kind::Mp3 => mp3_to_wav(bytes),
        Kind::Unknown => Err("the answer is not audio".into()),
    }
}

fn check_pcm_wav(bytes: &[u8]) -> Result<(), &'static str> {
    const INVALID: &str = "invalid PCM WAV audio";
    fn word(b: &[u8]) -> u16 {
        u16::from_le_bytes(b.try_into().unwrap())
    }
    fn dword(b: &[u8]) -> usize {
        u32::from_le_bytes(b.try_into().unwrap()) as usize
    }
    if bytes.len() < 12
        || &bytes[..4] != b"RIFF"
        || &bytes[8..12] != b"WAVE"
        || dword(&bytes[4..8]) != bytes.len() - 8
    {
        return Err(INVALID);
    }
    let mut chunks = &bytes[12..];
    let (mut format, mut data) = (None, None);
    while let Some((head, rest)) = chunks.split_first_chunk::<8>() {
        let n = dword(&head[4..]);
        let (body, tail) = rest
            .split_at_checked(n.saturating_add(n % 2))
            .ok_or(INVALID)?;
        match &head[..4] {
            b"fmt " if format.is_none() && n >= 16 => {
                let channels = word(&body[2..4]);
                let rate = dword(&body[4..8]);
                let bits = word(&body[14..16]);
                if word(&body[..2]) != 1
                    || !matches!(channels, 1 | 2)
                    || !(8_000..=192_000).contains(&rate)
                    || !matches!(bits, 8 | 16 | 24 | 32)
                {
                    return Err(INVALID);
                }
                let frame = usize::from(channels * (bits / 8));
                if usize::from(word(&body[12..14])) != frame || dword(&body[8..12]) != rate * frame
                {
                    return Err(INVALID);
                }
                format = Some((rate, frame));
            }
            b"data" if data.is_none() => data = Some(n),
            b"fmt " | b"data" => return Err(INVALID),
            _ => {}
        }
        chunks = tail;
    }
    let ((rate, frame), n) = format.zip(data).ok_or(INVALID)?;
    if !chunks.is_empty() || n == 0 || n % frame != 0 {
        return Err(INVALID);
    }
    if n / frame > rate * MAX_SECONDS {
        return Err(TOO_LONG);
    }
    Ok(())
}

fn mp3_to_wav(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let source = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&Hint::new(), source, Default::default(), Default::default())
        .map_err(|e| e.to_string())?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("no MP3 track")?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("no MP3 parameters")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &Default::default())
        .map_err(|e| e.to_string())?;

    let mut spec = None;
    let mut samples = Vec::<i16>::new();
    let mut wav = vec![0; 44]; // header is filled once the sample count is known
    while let Some(packet) = format.next_packet().map_err(|e| e.to_string())? {
        if packet.track_id != track_id {
            continue;
        }
        let pcm = decoder.decode(&packet).map_err(|e| e.to_string())?;
        let rate = pcm.spec().rate();
        let channels = pcm.spec().channels().count();
        if !(8_000..=48_000).contains(&rate) || !matches!(channels, 1 | 2) {
            return Err("invalid MP3 sample rate or channel count".into());
        }
        if *spec.get_or_insert((rate, channels)) != (rate, channels) {
            return Err("MP3 format changed during playback".into());
        }
        let frame_bytes = channels * 2;
        if (wav.len() - 44) / frame_bytes + pcm.frames() > rate as usize * MAX_SECONDS {
            return Err(TOO_LONG.into());
        }
        samples.clear();
        pcm.copy_to_vec_interleaved(&mut samples);
        wav.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    }
    let (rate, channels) = spec.filter(|_| wav.len() > 44).ok_or("empty MP3 audio")?;
    write_wav_header(&mut wav, rate, channels as u16);
    Ok(wav)
}

fn write_wav_header(wav: &mut [u8], rate: u32, channels: u16) {
    let len = wav.len() as u32;
    let frame = channels * 2; // signed little-endian 16-bit PCM
    wav[..4].copy_from_slice(b"RIFF");
    wav[4..8].copy_from_slice(&(len - 8).to_le_bytes());
    wav[8..16].copy_from_slice(b"WAVEfmt ");
    wav[16..20].copy_from_slice(&16_u32.to_le_bytes());
    wav[20..22].copy_from_slice(&1_u16.to_le_bytes());
    wav[22..24].copy_from_slice(&channels.to_le_bytes());
    wav[24..28].copy_from_slice(&rate.to_le_bytes());
    wav[28..32].copy_from_slice(&(rate * u32::from(frame)).to_le_bytes());
    wav[32..34].copy_from_slice(&frame.to_le_bytes());
    wav[34..36].copy_from_slice(&16_u16.to_le_bytes());
    wav[36..40].copy_from_slice(b"data");
    wav[40..44].copy_from_slice(&(len - 44).to_le_bytes());
}

#[cfg(windows)]
fn play_wav(bytes: &[u8]) -> Result<(), String> {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn PlaySoundW(sound: *const u16, module: *const std::ffi::c_void, flags: u32) -> i32;
    }
    // SND_MEMORY | SND_NODEFAULT, synchronous: the buffer outlives playback.
    let ok = unsafe { PlaySoundW(bytes.as_ptr().cast(), std::ptr::null(), 0x0006) };
    (ok != 0)
        .then_some(())
        .ok_or_else(|| "could not play WAV audio".into())
}

#[cfg(not(windows))]
fn play_wav(bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    // afplay needs a path; aplay accepts one too. create_new keeps an existing file untouched.
    let name = format!(
        "sozluk-audio-{}-{}.wav",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let path = std::env::temp_dir().join(name);
    let mut file = std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
    let written = file.write_all(bytes);
    drop(file);
    let result = written.map(|()| {
        let commands: &[&str] = if cfg!(target_os = "macos") {
            &["afplay"]
        } else {
            &["pw-play", "paplay", "aplay"]
        };
        commands.iter().any(|command| {
            std::process::Command::new(command)
                .arg(&path)
                .status()
                .is_ok_and(|s| s.success())
        })
    });
    let _ = std::fs::remove_file(path);
    if result.unwrap_or(false) {
        Ok(())
    } else {
        Err("could not play WAV audio".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ffmpeg -f lavfi -i "sine=frequency=440:sample_rate=24000:duration=0.25"
    //   -c:a libmp3lame -b:a 32k -reservoir 0 -map_metadata -1 -id3v2_version 0 -write_xing 0 ozel-tone.mp3
    const TONE: &[u8] = include_bytes!("../../tests/fixtures/ozel-tone.mp3");

    #[test]
    fn a_tdk_shaped_mp3_decodes_to_pcm_and_pcm_passes_through() {
        assert_eq!(&TONE[..2], &[0xff, 0xf3]); // MPEG-2 Layer III, no metadata or filename hint
        let wav = playback_wav(TONE.to_vec()).unwrap();
        assert_eq!(check_pcm_wav(&wav), Ok(()));
        assert_eq!(&wav[22..28], &[1, 0, 192, 93, 0, 0]); // mono at 24 kHz
        assert!(wav.len() > 44 + 24_000 / 2);
        assert!(
            wav[44..]
                .as_chunks::<2>()
                .0
                .iter()
                .any(|s| i16::from_le_bytes(*s).abs_diff(0) > 100)
        );
        assert_eq!(playback_wav(wav.clone()).unwrap(), wav);
    }

    #[test]
    fn the_bytes_decide_what_audio_is_not_the_name() {
        // TDK's `.wav` is MP3: with a frame header, or after an ID3 tag.
        assert_eq!(sniff(TONE), Kind::Mp3);
        assert_eq!(sniff(b"ID3\x04\0\0\0\0\0\0"), Kind::Mp3);
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVE"), Kind::Wav);
        assert_eq!(sniff(b"<html>"), Kind::Unknown);
        assert_eq!(sniff(b""), Kind::Unknown);
        assert_eq!(sniff(&[0xff]), Kind::Unknown);
        assert!(playback_wav(b"<html>not audio".to_vec()).is_err());
        // The GTS code goes to the same `/ses/` address, with the site's headers.
        let req = crate::dict::request(&audio_url("k0682").unwrap());
        assert_eq!(req.url(), "https://api.sozluk.gov.tr/ses/k0682.wav");
        assert_eq!(req.header("Origin"), Some("https://sozluk.gov.tr"));
    }

    #[test]
    fn audio_rejects_oversize_overlong_and_invalid_inputs() {
        assert!(playback_wav(b"not audio".to_vec()).is_err());
        assert!(
            playback_wav(vec![0; MAX_INPUT as usize + 1])
                .unwrap_err()
                .contains("size")
        );
        assert_eq!(playback_wav(TONE.repeat(61)), Err(TOO_LONG.into()));
        let mut wav = vec![0; 44 + (8_000 * MAX_SECONDS + 1) * 2];
        write_wav_header(&mut wav, 8_000, 1);
        assert_eq!(playback_wav(wav.clone()), Err(TOO_LONG.into()));
        wav[8] = 0;
        assert!(playback_wav(wav).is_err());
    }
}
