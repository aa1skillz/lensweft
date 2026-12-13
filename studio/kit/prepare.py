"""Stage the four pinned Kit crates from a local Git mirror or an explicit fetch."""

import hashlib
import io
from pathlib import Path
import stat
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parent
REV = 'e4017e99e9bf629be9122f70dd29906b9c702b71'
ORIGIN = 'https://github.com/longbridge/gpui-kit.git'
CRATES = ['crates/' + name for name in ('assets', 'base', 'component', 'component-macros')]
EXPECTED = 'd844d796b4af767b816564caeaf6e33a2e5a23175880ba958b4e0959a8b4238b'


def digest(root):
    result = hashlib.sha256()
    pending = [root]
    while pending:
        path = pending.pop()
        info = path.lstat()
        if getattr(info, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise SystemExit('Unexpected Kit reparse point')
        if stat.S_ISDIR(info.st_mode):
            pending.extend(sorted(path.iterdir(), key=lambda child: child.name, reverse=True))
        elif stat.S_ISREG(info.st_mode) and path != root:
            result.update(path.relative_to(root).as_posix().encode() + b'\0')
            result.update(hashlib.sha256(path.read_bytes()).digest())
        else:
            raise SystemExit('Unexpected Kit link or unsupported entry')
    return result.hexdigest()


def prepare(source):
    target = ROOT.parents[1] / '.gpui-kit'
    with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
        tmp = Path(tmp)
        if source == '--fetch':
            source = tmp / 'mirror'
            subprocess.run(['git', 'init', '--bare', source], check=True)
            subprocess.run(['git', '-C', source, 'fetch', '--depth=1', '--no-tags',
                            ORIGIN, REV], check=True)
        raw = subprocess.check_output(['git', '-c', 'core.autocrlf=false', '-c', 'core.eol=lf',
                                       '-C', source, 'archive', REV,
                                       'Cargo.toml', 'README.md', 'LICENSE-APACHE', *CRATES])
        tree = tmp / 'source'
        with tarfile.open(fileobj=io.BytesIO(raw)) as archive:
            # Materialize the upstream license symlink on Windows too.
            for member in archive:
                if member.name == 'crates/component-macros/LICENSE-APACHE':
                    continue
                if not (member.isfile() or member.isdir()):
                    raise SystemExit('Unexpected Kit archive entry')
                archive.extract(member, tree, filter='data')
        (tree / 'crates/component-macros/LICENSE-APACHE').write_bytes(
            (tree / 'LICENSE-APACHE').read_bytes())
        patch = (ROOT / 'license.patch').read_text(encoding='utf-8').encode()
        subprocess.run(['git', '-c', 'core.autocrlf=false', '-c', 'core.eol=lf',
                        'apply', '--no-index', f'--directory={tree.relative_to(target.parent).as_posix()}', '-'],
                       cwd=target.parent, input=patch, check=True)
        if digest(tree) != EXPECTED:
            raise SystemExit('Kit source or license patch checksum mismatch')
        # Cargo resolves a registry override from the consuming workspace.
        # Point inheritance back to Kit without changing its dependency graph.
        manifest = tree / 'crates/component/Cargo.toml'
        manifest.write_bytes(manifest.read_bytes().replace(
            b'[package]\n', b'[package]\nworkspace = "../.."\n', 1))
        notice = (tree / 'crates/assets/LICENSE-LUCIDE').read_text(encoding='utf-8')
        template = (ROOT.parent / 'about.hbs').read_text(encoding='utf-8')
        # Hero's earlier Lucide release has the same license body.
        if f'Lucide 1.43.0 (gpui-kit-assets)\n\n{notice}' not in template:
            raise SystemExit('Missing Kit Lucide notice')
        if target.exists() or target.is_symlink():
            if digest(target) != digest(tree):
                raise SystemExit('Existing Kit source differs from the pin')
        else:
            tree.rename(target)


if __name__ == '__main__':
    if len(sys.argv) != 2:
        raise SystemExit('Usage: prepare.py PATH_TO_GIT_MIRROR | --fetch')
    prepare(sys.argv[1])
