# Anlam modelinin lisansları / Licences of the meaning model

The files of the release `anlamdan-1`, which Sözlük downloads when the meaning model is downloaded in Settings:

- `anlamdan-medium`, and `anlamdan-small`, which no version of Sözlük uses: made by `tools/build-reverse-model.py` from
  [intfloat/multilingual-e5-small](https://huggingface.co/intfloat/multilingual-e5-small) and
  [intfloat/multilingual-e5-base](https://huggingface.co/intfloat/multilingual-e5-base) (MIT), with fewer word pieces
  and weights as signed bytes. The packs also hold vectors computed from the meanings of TDK's dictionary.
- `onnxruntime`: the library of Microsoft's [ONNX Runtime](https://github.com/microsoft/onnxruntime) 1.32.0 (MIT),
  unchanged. Its third-party notices are in the release's `LICENSES.txt`.

Both are under this licence:

MIT License

Copyright (c) Microsoft Corporation

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
