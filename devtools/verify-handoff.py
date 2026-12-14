#!/usr/bin/env python3
"""Verify a local Lensweft delta bundle. Never fetch into the receiving clone."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_header(stream, args):
    # Deliberately narrow: no filters, additional prerequisites or hidden refs.
    line = stream.readline(128)
    if line == b'# v3 git bundle\n':
        require(stream.readline(128) == b'@object-format=sha1\n', 'expected SHA-1 bundle')
    else:
        require(line == b'# v2 git bundle\n', 'expected v2 or v3 bundle')
    base = stream.readline(8192)
    require(base.endswith(b'\n') and base.split(b' ', 1)[0].rstrip(b'\n')
            == f'-{args.base}'.encode(), 'wrong or missing prerequisite')
    expected = f'{args.head} refs/heads/{args.branch}\n'.encode()
    require(stream.readline(1024) == expected and stream.readline(2) == b'\n',
            'expected exactly one matching branch and commit')


def verify(args, scratch):
    for label in ('base', 'head', 'tree', 'sha256'):
        width = 64 if label == 'sha256' else 40
        require(re.fullmatch('[0-9a-f]{%d}' % width, getattr(args, label)),
                f'expected full lowercase hex --{label}')
    require(args.head != args.base, 'expected a non-empty commit range')
    require(re.fullmatch(r'[a-zA-Z0-9][a-zA-Z0-9._/-]{0,254}', args.branch),
            'expected a short ASCII branch name')
    require(args.bundle.is_file() and not args.bundle.is_symlink(), 'expected a local regular file')
    snapshot = scratch / 'candidate.bundle'
    with args.bundle.open('rb') as source, snapshot.open('xb') as out:
        shutil.copyfileobj(source, out)
    with snapshot.open('rb') as stream:
        require(hashlib.file_digest(stream, 'sha256').hexdigest() == args.sha256,
                'bundle SHA-256 mismatch')
        stream.seek(0)
        check_header(stream, args)

    # Ignore inherited repository selectors, config overrides, templates and
    # remotes. All Git operations except locating the object store run in a
    # new bare repository. Never check out the imported tree or run its code.
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith('GIT_')}
    env.update(GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL=os.devnull,
               GIT_NO_LAZY_FETCH='1', GIT_ALLOW_PROTOCOL='', GIT_OPTIONAL_LOCKS='0')

    def git(*command, cwd=scratch, extra=None, stdout=subprocess.PIPE, **kwargs):
        result = subprocess.run(
            ['git', '--no-replace-objects', '-c', f'core.hooksPath={scratch / "no-hooks"}',
             '-c', 'core.fsmonitor=false', *command],
            cwd=cwd, env=env | (extra or {}), stderr=subprocess.PIPE, stdout=stdout, **kwargs)
        require(result.returncode == 0, f'Git {command[0]} rejected input or prerequisites')
        return result.stdout

    objects = git('rev-parse', '--path-format=absolute', '--git-path', 'objects', cwd=Path.cwd())
    git('init', '--quiet', '--bare', '--template=', '--object-format=sha1')
    git('check-ref-format', 'refs/heads/' + args.branch)
    # Do not use the receiving clone as an alternate when verifying the delta:
    # a previously imported HEAD there could hide an incomplete transfer.
    with tempfile.TemporaryFile(dir=scratch) as pack:
        git('pack-objects', '--revs', '--stdout', input=(args.base + '\n').encode(),
            stdout=pack, extra={'GIT_OBJECT_DIRECTORY': os.fsdecode(objects.rstrip(b'\n'))})
        pack.seek(0)
        git('index-pack', '--stdin', stdin=pack)
    git('update-ref', 'refs/heads/base', args.base)
    git('bundle', 'verify', '--quiet', str(snapshot))
    git('bundle', 'unbundle', str(snapshot))
    require(git('cat-file', '-t', args.head).strip() == b'commit', 'expected commit')
    git('merge-base', '--is-ancestor', args.base, args.head)
    tree = git('rev-parse', '--verify', args.head + '^{tree}').strip().decode()
    require(tree == args.tree, 'tree mismatch')
    git('fsck', '--strict', '--no-progress', '--no-dangling', args.head)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('bundle', type=Path)
    for field in ('base', 'head', 'tree', 'branch', 'sha256'):
        parser.add_argument('--' + field, required=True)
    args = parser.parse_args()
    try:
        with tempfile.TemporaryDirectory() as temp:
            verify(args, Path(temp).resolve())
    except (ValueError, OSError) as error:
        print(f'FAIL: {error}', file=sys.stderr)
        return 1
    print(f'PASS: {args.branch} {args.base}..{args.head} tree={args.tree} sha256={args.sha256}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
