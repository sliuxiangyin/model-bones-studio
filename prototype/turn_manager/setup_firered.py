"""Windows x64 asset setup only. No Python required at runtime."""
import hashlib, subprocess, zipfile
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor

root = Path(__file__).resolve().parent / 'models' / 'firered'
base = 'https://hf-mirror.com/FireRedTeam/FireRedChat-turn-detector/resolve/1a53b2145cdac39f247a8d55922630635aadfaef/'
model = 'chinese_best_model_q8.onnx'
wheel = 'https://files.pythonhosted.org/packages/4c/06/9c765e66ad32a7e709ce4cb6b95d7eaa9cb4d92a6e11ea97c20ffecaf765/onnxruntime-1.22.1-cp313-cp313-win_amd64.whl'

def fetch(item):
    name, url, digest = item
    path = root / name
    path.parent.mkdir(exist_ok=True, parents=True)
    def valid(p):
        if len(digest) == 40:
            data = p.read_bytes()
            return hashlib.sha1(b'blob %d\0' % len(data) + data).hexdigest() == digest
        with p.open('rb') as f:
            return hashlib.file_digest(f, 'sha256').hexdigest() == digest
    if not path.exists() or not valid(path):
        part = path.with_suffix(path.suffix + '.part')
        subprocess.run(['curl', '-fsSL', '--retry', '2', '--max-time', '300', url, '-o', str(part)], check=True)
        if not valid(part):
            raise ValueError('checksum mismatch: ' + name)
        part.replace(path)
    print('verified', name, flush=True)
    if name.endswith('.whl'):
        with zipfile.ZipFile(path) as z:
            for file in ['onnxruntime.dll', 'onnxruntime_providers_shared.dll']:
                (root / file).write_bytes(z.read('onnxruntime/capi/' + file))
            for file in ['LICENSE', 'ThirdPartyNotices.txt']:
                if 'onnxruntime/' + file in z.namelist():
                    (root / file).write_bytes(z.read('onnxruntime/' + file))

if __name__ == '__main__':
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(fetch, [(model, base + model, 'e0738b2d2f8cf17ee75fc8ac8a36f2b0a9dcb29f288387df4ab7554f0c3f6317'),
            ('tokenizer/tokenizer.json', base + 'tokenizer/tokenizer.json', '21f54a4b56685f29358f3a8de1f5b8d827357d07'),
            ('runtime.whl', wheel, '70980d729145a36a05f74b573435531f55ef9503bcda81fc6c3d6b9306199982')]))
