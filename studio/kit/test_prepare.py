"""Offline staging checks against the pinned Git mirror."""

from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def check(mirror):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        kit = root / 'studio/kit'
        kit.mkdir(parents=True)
        source = Path(__file__).resolve().parent
        for name in ('prepare.py', 'license.patch', '../about.hbs'):
            shutil.copyfile(source / name, kit / name)
        command = [sys.executable, '-I', kit / 'prepare.py', mirror]

        def refused(reason):
            run = subprocess.run(command, capture_output=True, text=True)
            if not run.returncode or reason not in run.stderr:
                raise RuntimeError(f'Expected refusal {reason!r}, got {run.stderr!r}')

        subprocess.run(command, check=True)
        subprocess.run(command, check=True)
        target = root / '.gpui-kit/crates/component/Cargo.toml'
        target.write_bytes(b'changed')
        refused('Existing Kit source differs')
        if target.read_bytes() != b'changed':
            raise RuntimeError('Existing source overwritten')
        template = kit.parent / 'about.hbs'
        notices = template.read_text(encoding='utf-8')
        template.write_text(notices.split('Lucide 1.43.0')[0], encoding='utf-8')
        refused('Missing Kit Lucide notice')


if __name__ == '__main__':
    check(Path(sys.argv[1]).resolve())
