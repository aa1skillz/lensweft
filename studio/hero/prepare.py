"""Prepare the pinned HeroGPUI source from a local crates.io archive, offline."""

import hashlib
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parent
PACKAGE = 'herogpui-components-0.16.0'
SHA256 = 'e4a8a54b3b6802094bed6de3bc7779e9a0a56e0a920afa5e979c90bfc6928fd7'
INPUT_SHA256 = '46ec5e4cb17594113317ea4a42122385c6749b4905d141e844107df3f6fb911d'


def prepare(archive):
    target = ROOT / PACKAGE
    with archive.open('rb') as source, tempfile.TemporaryDirectory(dir=ROOT) as temp:
        if hashlib.file_digest(source, 'sha256').hexdigest() != SHA256:
            raise SystemExit('Wrong HeroGPUI archive checksum')
        source.seek(0)
        with tarfile.open(fileobj=source) as crate:
            crate.extractall(temp, filter='data')
        tree = Path(temp) / PACKAGE
        patch = (ROOT / 'input.patch').read_text(encoding='utf-8').encode('utf-8')
        # Keep the archive's LF bytes independent of the host checkout policy.
        subprocess.run(['git', '-c', 'core.autocrlf=false', '-c', 'core.eol=lf', 'apply', '-'],
                       input=patch, cwd=tree, check=True)
        if hashlib.sha256((tree / 'src/input.rs').read_bytes()).hexdigest() != INPUT_SHA256:
            raise SystemExit('Unexpected patched Input source')
        template = (ROOT.parent / 'about.hbs').read_text(encoding='utf-8')
        for name in ('NOTICE', 'assets/lucide/LICENSE'):
            if (tree / name).read_text(encoding='utf-8') not in template:
                raise SystemExit(f'Missing HeroGPUI notice in about.hbs: {name}')
        if target.exists():
            if files(target) != files(tree):
                raise SystemExit('Prepared HeroGPUI differs from the pinned source and patch')
        else:
            tree.rename(target)


def files(root):
    return {p.relative_to(root): hashlib.sha256(p.read_bytes()).digest()
            for p in root.rglob('*') if p.is_file()}


if __name__ == '__main__':
    if len(sys.argv) != 2:
        raise SystemExit('Usage: prepare.py PATH_TO_CRATE')
    prepare(Path(sys.argv[1]))
