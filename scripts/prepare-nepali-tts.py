#!/usr/bin/env python3
"""Prepare pinned, self-hosted Sherpa/Piper (Nepali and English) and Shruti (optional Nepali) assets. No inference runs on the server."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import tarfile
import tempfile
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
RUNTIME = 'https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-wasm-simd-1.13.8-vits-piper-en_US-libritts_r-medium.tar.bz2'
MODEL = 'https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-ne_NP-google-x_low.tar.bz2'
INPUTS = {
    'espeak-source.zip': ('https://github.com/csukuangfj/espeak-ng/archive/ed530aa113046142eb5115cf2fc9157854d0ffe1.zip', 'e4e262cbe34f7fe21f91f1ba3397f2728e1f30eafbae7853f2b753a9ed13f0dd'),
    'phonemizer-source.zip': ('https://github.com/csukuangfj/piper-phonemize/archive/f3ff95afc03640bc1399e113e83361192a2fafb4.zip', 'd9cca4e2bdc7d6dd8dffb96a4668283dbd3f77a9c194a3e530c1e8eba9406a5d'),
    'runtime.tar.bz2': (RUNTIME, '86b3ba0f730a09cc0f301ae3072ffd1877055beaeebbf30b665417805295b461'),
    'english-nepali-medium.tar.bz2': ('https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-ne_NP-google-medium-int8.tar.bz2', 'ca1a5a1d6ec542198709b7b30b30e42a7695eea210344675bf7d99e1fc41e7b5'),
    'nepali.tar.bz2': (MODEL, '135690fa3b6d43fe8c5f270c7bbb3fa927eed0a98d6ac07494a7ec70e7607ede'),
}
MODEL_REVISION = 'c10ece1aade47bb51c153c893d14e5bf8e5b7117'
VERSION = 'sherpa-1.13.8-shruti-0.9.0-3'
# Files taken from the Shruti 0.9.0 Chrome extension (njdmeclhldchoimojpiecalebabdhcig).
SHRUTI = ROOT / 'vendor/shruti-0.9.0.zip'
SHRUTI_SHA256 = 'c244960ee33b12843a1e6749940746a8ca0d3713f9c07593572c0803cf6a6d4d'
SHRUTI_FILES = {
    'ort.mjs': 'vendor/ort/ort.wasm.min.mjs',
    'ort-wasm-simd-threaded.mjs': 'vendor/ort/ort-wasm-simd-threaded.mjs',
    'ort-wasm-simd-threaded.wasm': 'vendor/ort/ort-wasm-simd-threaded.wasm',
    'pyodide.mjs': 'vendor/pyodide/pyodide.mjs',
    'pyodide.asm.js': 'vendor/pyodide/pyodide.asm.js',
    'pyodide.asm.wasm': 'vendor/pyodide/pyodide.asm.wasm',
    'python_stdlib.zip': 'vendor/pyodide/python_stdlib.zip',
    'pyodide-lock.json': 'vendor/pyodide/pyodide-lock.json',
    'shruti-frontend.zip': 'models/frontend.zip',
    'shruti-vocab.json': 'models/vocab.json',
    'shruti-export.json': 'models/export.json',
    'shruti-front.onnx': 'models/front.onnx',
    'shruti-acoustic.onnx': 'models/acoustic.onnx',
    'shruti-decoder.onnx': 'models/decoder.onnx',
}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def download(url, path):
    print('Downloading', url, flush=True)
    temporary = path.with_name(path.name + '.download')
    with urllib.request.urlopen(url, timeout=180) as response, temporary.open('wb') as output:
        while block := response.read(1024 * 1024):
            output.write(block)
    temporary.replace(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--downloads', type=Path, default=Path(tempfile.gettempdir()) / 'nepali-tts-downloads')
    parser.add_argument('--version', default=VERSION, help='Versioned asset directory and browser cache identity')
    parser.add_argument('--output', type=Path, default=ROOT / 'static/tts/assets')
    parser.add_argument('--shruti', type=Path, default=SHRUTI, help='Pinned Shruti 0.9.0 archive')
    args = parser.parse_args()
    args.downloads.mkdir(parents=True, exist_ok=True)
    if not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9._-]*', args.version):
        raise SystemExit('Invalid asset version')
    out = args.output / args.version
    out.mkdir(parents=True, exist_ok=True)
    for name, (url, expected) in INPUTS.items():
        path = args.downloads / name
        if not path.exists():
            download(url, path)
        if digest(path.read_bytes()) != expected:
            raise SystemExit(f'Checksum mismatch: {path}. Remove the partial download and retry.')
    with tarfile.open(args.downloads / 'runtime.tar.bz2') as archive:
        runtime = {m.name: archive.extractfile(m).read() for m in archive if m.isfile() and
                   (m.name.endswith(('.js', '.wasm')) or 'piper-phonemize' in m.name and m.name.endswith('.data'))}
    def runtime_file(name):
        matches = [data for path, data in runtime.items() if path.endswith('/' + name)]
        if len(matches) != 1:
            raise RuntimeError(f'Expected exactly one upstream asset {name}')
        return matches[0]
    models = {}
    model_assets = {}
    for language, archive_name, model_name, speaker_ids, rate, voice in [
        ('ne', 'nepali.tar.bz2', 'ne_NP-google-x_low.onnx', list(range(18)), 16000, 'ne'),
        ('en', 'english-nepali-medium.tar.bz2', 'ne_NP-google-medium.onnx', list(range(18)), 22050, 'en-us'),
    ]:
        with tarfile.open(args.downloads / archive_name) as archive:
            members = {Path(m.name).name: archive.extractfile(m).read() for m in archive
                       if m.isfile() and Path(m.name).name in [model_name, 'tokens.txt', 'MODEL_CARD']}
        weights, tokens = members[model_name], members['tokens.txt']
        model_assets[language + '.data'] = weights + tokens
        model_assets[language + '-MODEL_CARD'] = members['MODEL_CARD']
        models[language] = {'file': language + '.data', 'modelBytes': len(weights), 'speakers': speaker_ids,
                            'sampleRate': rate, 'phonemeVoice': voice, 'name': model_name}
    # A Nepali woman's voice reads English too: eSpeak's English sounds are mapped to Nepali ones in worker.js.
    models['en'].update(speaker=16, modelLanguage='ne')
    if digest(args.shruti.read_bytes()) != SHRUTI_SHA256:
        raise SystemExit(f'Checksum mismatch: {args.shruti}')
    with zipfile.ZipFile(args.shruti) as archive:
        shruti = {name: archive.read(path) for name, path in SHRUTI_FILES.items()}
    exported = json.loads(shruti['shruti-export.json'])
    for part, info in exported['files'].items():
        if digest(shruti[f'shruti-{part}.onnx']) != info['sha256']:
            raise RuntimeError(f'Shruti {part} model does not match its export metadata')
    model_assets.update(shruti)
    # Optional Nepali voice. Speakers 18 and 19 are Shruti's styles 0 (news) and 1 (audiobook).
    shruti_voice = {'speakers': [18, 19], 'sampleRate': 24000, 'name': 'shruti-0.9.0'}
    glue = runtime_file('sherpa-onnx-wasm-main-tts.js').decode()
    # Start with an empty MEMFS. Load one language at a time using exported FS methods.
    glue, count = re.subn(r'loadPackage\(\{files:.*?remote_package_size:\d+\}\)',
                         lambda _: 'loadPackage({"files":[],"remote_package_size":0})', glue, count=1)
    if count != 1:
        raise RuntimeError('Upstream preload format changed; review before repackaging.')
    # Scope each Emscripten runtime so the phonemizer and inference engine can share a worker.
    def factory(code, name):
        return (f'self.{name} = function(options) {{ return new Promise((resolve, reject) => {{\nvar Module = options;\n'
                'Module.onRuntimeInitialized = () => resolve(Module);\n'
                'Module.onAbort = reason => reject(new Error(String(reason)));\n' + code + '\n}); };\n').encode()
    assets = {
        'sherpa-runtime.js': factory(glue, 'createNepaliInferenceModule'),
        'sherpa.wasm': runtime_file('sherpa-onnx-wasm-main-tts.wasm'),
        'sherpa-bindings.js': runtime_file('sherpa-onnx-tts.js'),
        'phonemizer-runtime.js': factory(runtime_file('piper-phonemize-wasm-main.js').decode(), 'createNepaliPhonemeModule'),
        'phonemizer.wasm': runtime_file('piper-phonemize-wasm-main.wasm'),
        'phonemizer.data': runtime_file('piper-phonemize-wasm-main.data'),
        'phonemizer-bindings.js': ('self.createNepaliPhonemizer = function(Module) {\n' + runtime_file('piper-phonemize.js').decode() +
                                  '\nreturn { initialize: piperPhonemizeInitialize, phonemize: piperPhonemize };\n};').encode(),
        **model_assets,
    }
    config_path = args.downloads / 'model-config.json'
    if not config_path.exists():
        download(f'https://huggingface.co/rhasspy/piper-voices/resolve/{MODEL_REVISION}/ne/ne_NP/google/x_low/ne_NP-google-x_low.onnx.json', config_path)
    config = json.loads(config_path.read_text())
    if config['num_speakers'] != 18 or config['espeak']['voice'] != 'ne' or config['audio']['sample_rate'] != 16000:
        raise RuntimeError('Unexpected model configuration')
    assets['model-config.json'] = config_path.read_bytes()
    for source in ['espeak-source.zip', 'phonemizer-source.zip']:
        assets[source] = (args.downloads / source).read_bytes()
    manifest = {'version': args.version, 'modelRevision': MODEL_REVISION, 'runtimeVersion': '1.13.8',
                'models': models, 'shruti': shruti_voice, 'assets': {}}
    for name, content in assets.items():
        (out / name).write_bytes(content)
        manifest['assets'][name] = {'bytes': len(content), 'sha256': digest(content)}
    (args.output / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
    print(json.dumps({'directory': str(out), 'totalBytes': sum(len(v) for v in assets.values()), 'models': models}, indent=2))


if __name__ == '__main__':
    main()
