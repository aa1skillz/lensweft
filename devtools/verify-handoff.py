#!/usr/bin/env python3
"""Verify a local Lensweft delta bundle. Never fetch into the receiving clone."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import signal
import stat
import subprocess
import sys
import tempfile
import time

try:
    import resource
except ImportError:
    resource = None


MIB = 1024 * 1024
MAX_BUNDLE_BYTES = 32 * MIB
MAX_BASE_OBJECTS = 100_000
MAX_BASE_BYTES = 64 * MIB
MAX_GIT_FILE_BYTES = 96 * MIB
MAX_GIT_MEMORY_BYTES = 512 * MIB
MAX_GIT_OUTPUT = 8 * MIB
VERIFY_SECONDS = 30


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


def remaining(deadline):
    seconds = deadline - time.monotonic()
    require(seconds > 0, 'verification time limit exceeded')
    return seconds


def copy_snapshot(source_path, snapshot, expected_hash, deadline):
    # Obtain the metadata from the actual open handle. O_NONBLOCK prevents
    # opening a FIFO from waiting for another process; refuse non-regular files.
    require(not source_path.is_symlink(), 'expected a local regular file')
    fd = os.open(source_path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    digest = hashlib.sha256()
    with os.fdopen(fd, 'rb') as source, snapshot.open('xb') as out:
        info = os.fstat(source.fileno())
        require(stat.S_ISREG(info.st_mode), 'expected a local regular file')
        require(info.st_size <= MAX_BUNDLE_BYTES, 'bundle size limit exceeded')
        copied = 0
        while True:
            remaining(deadline)
            block = source.read(min(1024 * 1024, MAX_BUNDLE_BYTES - copied + 1))
            if not block:
                break
            copied += len(block)
            require(copied <= MAX_BUNDLE_BYTES, 'bundle size limit exceeded')
            digest.update(block)
            out.write(block)
    require(digest.hexdigest() == expected_hash, 'bundle SHA-256 mismatch')


def constrain_git():
    # The verifier itself is a single-threaded POSIX CLI. Limits apply to
    # Git and its children before parsing repository or pack data.
    for kind, cap in ((resource.RLIMIT_AS, MAX_GIT_MEMORY_BYTES),
                      (resource.RLIMIT_FSIZE, MAX_GIT_FILE_BYTES),
                      (resource.RLIMIT_CORE, 0)):
        previous = resource.getrlimit(kind)
        allowed = min([cap, *(value for value in previous if value != resource.RLIM_INFINITY)])
        resource.setrlimit(kind, (allowed, allowed))


def run_git(command, *, cwd, env, scratch, deadline, output=None, **kwargs):
    # Store output in a private, file-size-limited sink rather than buffering
    # attacker-influenced stdout/stderr in memory. All commands share a budget.
    remaining(deadline)
    with tempfile.TemporaryFile(dir=scratch) as captured:
        kwargs.setdefault('stdin', subprocess.DEVNULL)
        with subprocess.Popen(
                ['git', '--no-replace-objects', '-c', f'core.hooksPath={scratch / "no-hooks"}',
                 '-c', 'core.fsmonitor=false', *command],
                cwd=cwd, env=env, stdout=captured if output is None else output,
                stderr=subprocess.DEVNULL, start_new_session=True, preexec_fn=constrain_git,
                **kwargs) as child:
            try:
                status = child.wait(timeout=remaining(deadline))
            except (subprocess.TimeoutExpired, ValueError):
                # Git may call a child Git (e.g. index-pack); stop the group.
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                child.wait()
                raise ValueError('verification time limit exceeded') from None
        require(status == 0, f'Git {command[0]} rejected input, prerequisites or resource limits')
        remaining(deadline)
        if output is not None:
            return b''
        captured.seek(0)
        result = captured.read(MAX_GIT_OUTPUT + 1)
        require(len(result) <= MAX_GIT_OUTPUT, 'Git output limit exceeded')
        return result


def check_base(git, base, scratch, object_env, deadline):
    ids = git('rev-list', '--objects', '--no-object-names', base, extra=object_env).splitlines()
    require(0 < len(ids) <= MAX_BASE_OBJECTS, 'base object count limit exceeded')
    require(all(re.fullmatch(rb'[0-9a-f]{40}', item) for item in ids), 'invalid base object list')
    with tempfile.TemporaryFile(dir=scratch) as request:
        request.write(b'\n'.join(ids) + b'\n')
        request.seek(0)
        sizes = git('cat-file', '--batch-check=%(objectsize)', stdin=request,
                    extra=object_env).splitlines()
    require(len(sizes) == len(ids), 'incomplete base object list')
    total = 0
    for size in sizes:
        require(0 < len(size) <= 16 and size.isdigit(), 'missing or invalid base object')
        total += int(size)
        require(total <= MAX_BASE_BYTES, 'base expanded-size limit exceeded')
    remaining(deadline)


def verify(args, scratch):
    require(sys.platform.startswith('linux') and resource is not None,
            'verification requires Linux to enforce Git resource limits')
    deadline = time.monotonic() + VERIFY_SECONDS
    for label in ('base', 'head', 'tree', 'sha256'):
        width = 64 if label == 'sha256' else 40
        require(re.fullmatch('[0-9a-f]{%d}' % width, getattr(args, label)),
                f'expected full lowercase hex --{label}')
    require(args.head != args.base, 'expected a non-empty commit range')
    require(re.fullmatch(r'[a-zA-Z0-9][a-zA-Z0-9._/-]{0,254}', args.branch),
            'expected a short ASCII branch name')
    snapshot = scratch / 'candidate.bundle'
    copy_snapshot(args.bundle, snapshot, args.sha256, deadline)
    with snapshot.open('rb') as stream:
        check_header(stream, args)

    # Ignore inherited repository selectors, config overrides, templates and
    # remotes. All Git operations except locating the object store run in a
    # new bare repository. Never check out the imported tree or run its code.
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith('GIT_')}
    env.update(GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL=os.devnull,
               GIT_NO_LAZY_FETCH='1', GIT_ALLOW_PROTOCOL='', GIT_OPTIONAL_LOCKS='0',
               GIT_TERMINAL_PROMPT='0')

    def git(*command, cwd=scratch, extra=None, **kwargs):
        return run_git(command, cwd=cwd, env=env | (extra or {}), scratch=scratch,
                       deadline=deadline, **kwargs)

    objects = git('rev-parse', '--path-format=absolute', '--git-path', 'objects', cwd=Path.cwd())
    object_dir = Path(os.fsdecode(objects.rstrip(b'\n')))
    require(object_dir.is_absolute() and object_dir.is_dir(), 'expected a local object store')
    for name in ('alternates', 'http-alternates'):
        entry = object_dir / 'info' / name
        require(not entry.is_symlink() and not entry.exists(), 'object store alternates refused')
    require(git('rev-parse', '--is-shallow-repository', cwd=Path.cwd()).strip() == b'false',
            'expected complete base history')
    git('init', '--quiet', '--bare', '--template=', '--object-format=sha1')
    git('check-ref-format', 'refs/heads/' + args.branch)
    # Do not use the receiving clone as an alternate when verifying the delta:
    # a previously imported HEAD there could hide an incomplete transfer.
    object_env = {'GIT_OBJECT_DIRECTORY': str(object_dir)}
    check_base(git, args.base, scratch, object_env, deadline)
    with tempfile.TemporaryFile(dir=scratch) as pack, tempfile.TemporaryFile(dir=scratch) as pins:
        pins.write((args.base + '\n').encode())
        pins.seek(0)
        git('pack-objects', '--revs', '--stdout', '--threads=1', '--window=0', '--no-reuse-delta',
            stdin=pins, output=pack, extra=object_env)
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
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        print(f'FAIL: {error}', file=sys.stderr)
        return 1
    print(f'PASS: {args.branch} {args.base}..{args.head} tree={args.tree} sha256={args.sha256}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
