// The files of the release [`BASE`] names, as `tools/build-reverse-model.py` printed them.

/// ONNX Runtime for this system; none for an Intel Mac.
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const RUNTIME: Option<File> = Some(File {
    name: "onnxruntime-1.32.0-windows-x86_64.dll",
    gz: 7_162_746,
    size: 20_602_168,
    sha256: "348c3d29d6995eee37e3451825eaddb7ea7400be3afda6ca2286b12bc775f042",
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RUNTIME: Option<File> = Some(File {
    name: "onnxruntime-1.32.0-linux-x86_64.so",
    gz: 13_107_284,
    size: 34_824_680,
    sha256: "4213d6d8c42ac4754865849cb139d31fc39127db6a326babf90bbc81a6eb52fc",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const RUNTIME: Option<File> = Some(File {
    name: "onnxruntime-1.32.0-macos-aarch64.dylib",
    gz: 13_413_983,
    size: 47_589_736,
    sha256: "51c5a25a3dfafd74f62f403e6e0dc7881d97c0e627c703a4d9548c5677abc8fd",
});
#[cfg(not(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
const RUNTIME: Option<File> = None;

/// The models to choose from.
pub const SIZES: [Size; 2] = [
    Size {
        key: "small",
        onnx: File {
            name: "anlamdan-small.onnx",
            gz: 25_150_717,
            size: 34_404_043,
            sha256: "a5b55c33dd45cef84e9b279a847cfb4bd3c52d9786c60828f65cca52bfe98227",
        },
        pack: File {
            name: "anlamdan-small.pack",
            gz: 23_718_939,
            size: 29_378_280,
            sha256: "843b1797a57af94a8d606f55cdb57ff731a59dde19532b7689a333ea72726439",
        },
    },
    Size {
        key: "medium",
        onnx: File {
            name: "anlamdan-medium.onnx",
            gz: 84_683_386,
            size: 110_864_972,
            sha256: "ddd2e7ab576a683bb3077bede1afe5d6a23f81569d17d8fd3c52acced4d7f11f",
        },
        pack: File {
            name: "anlamdan-medium.pack",
            gz: 23_819_661,
            size: 29_773_024,
            sha256: "a293bfddd2d70ee11122a17d04bcbc3e9c537c1c8880520da2ac13510334be04",
        },
    },
];
