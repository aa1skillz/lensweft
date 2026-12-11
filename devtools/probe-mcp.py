#!/usr/bin/env python3
"""Opt-in live stdio probe: starts core analysis and queries public gpui metadata."""
import json
from pathlib import Path
import selectors
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent


def probe(name, tool, arguments):
    with tempfile.TemporaryFile(mode='w+') as log:
        process = subprocess.Popen(
            ['bash', str(ROOT / 'devtools/mcp.sh'), name], cwd=ROOT,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True)
        selector = selectors.DefaultSelector()
        selector.register(process.stdout, selectors.EVENT_READ)

        def send(message):
            process.stdin.write(json.dumps({'jsonrpc': '2.0', **message}) + '\n')
            process.stdin.flush()

        def call(number, method, params):
            send({'id': number, 'method': method, 'params': params})
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline:
                if not selector.select(max(0, deadline - time.monotonic())):
                    break
                line = process.stdout.readline()
                if not line:
                    raise RuntimeError(f'{name}: server closed stdout')
                message = json.loads(line)
                if message.get('id') == number:
                    if 'error' in message:
                        raise RuntimeError(message['error'])
                    return message['result']
            raise TimeoutError(f'{name}: {method}')

        try:
            initialized = call(1, 'initialize', {
                'protocolVersion': '2025-11-25', 'capabilities': {},
                'clientInfo': {'name': 'lensweft-probe', 'version': '1'}})
            send({'method': 'notifications/initialized'})
            tools = call(2, 'tools/list', {})['tools']
            assert tool in {item['name'] for item in tools}
            result = call(3, 'tools/call', {'name': tool, 'arguments': arguments})
            assert not result.get('isError'), result
            content = '\n'.join(item.get('text', '') for item in result.get('content', []))
            assert content.strip(), result
            if name == 'cratesio':
                assert result['structuredContent']['crate']['name'] == 'gpui'
            else:
                assert 'EditorSession' in content, content
            print(f'PASS {name}: {initialized["serverInfo"]["version"]}, '
                  f'{len(tools)} tools, {tool} returned expected content', flush=True)
        finally:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            selector.close()
            process.stdin.close()
            process.stdout.close()


if __name__ == '__main__':
    probe('ra-core', 'rust_analyzer_symbols', {'file_path': 'crates/lensweft-editor/src/lib.rs'})
    probe('cratesio', 'get_crate_info', {'name': 'gpui'})
