#!/usr/bin/env python3
"""The engine on the Rust Session gives its plugins the sound asset store, in a worker and in the engine itself: a plugin
that plays only once oscairn.assets resolved its file (the asset synth fixture, as the Sampler is silent when its samples
do not resolve) is heard in a take, with its library registered in fresh data and home folders.

    rust_assets.py ENGINE ASSET_SYNTH
"""
import json
import os
import socket as sockets
import struct
import subprocess
import sys
import tempfile
import time

engine, fixture = sys.argv[1], sys.argv[2]


def rpc(path, method, params=None):
    with sockets.socket(sockets.AF_UNIX, sockets.SOCK_STREAM) as s:
        s.settimeout(30)
        s.connect(path)
        s.sendall((json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': method, 'params': params or {}}) + '\n').encode())
        data = b''
        while True:
            chunk = s.recv(65536)
            assert chunk, 'the engine closed the connection'
            data += chunk
            while b'\n' in data:
                line, data = data.split(b'\n', 1)
                reply = json.loads(line)
                if reply.get('id') == 1:
                    assert 'error' not in reply, (method, reply)
                    return reply['result']


def peak(wav):
    """The largest magnitude in a 32-bit float WAV file's data chunk."""
    data = open(wav, 'rb').read()
    at = 12
    while at + 8 <= len(data):
        kind, size = data[at:at + 4], struct.unpack('<I', data[at + 4:at + 8])[0]
        if kind == b'data':
            body = data[at + 8:at + 8 + size]
            return max((abs(x) for x in struct.unpack('<%df' % (len(body) // 4), body[:len(body) // 4 * 4])), default=0.0)
        at += 8 + size + (size & 1)
    raise AssertionError('no data chunk in ' + wav)


def heard(placement, worker):
    with tempfile.TemporaryDirectory() as home:
        data = os.path.join(home, 'data')
        library = os.path.join(home, 'Tones')
        os.makedirs(os.path.join(data, 'assets'))
        os.makedirs(library)
        with open(os.path.join(library, 'tone.txt'), 'w') as f:
            f.write('a tone\n')
        with open(os.path.join(data, 'assets', 'libraries.tsv'), 'w') as f:
            f.write('asset-synth-test\t\t%s\tTones\n' % library)
        path = os.path.join(home, 'run', 'engine.sock')
        os.mkdir(os.path.dirname(path), 0o700)
        env = {**os.environ, 'HOME': home, 'OSCAIRN_DATA_HOME': data, 'OSCAIRN_CONFIG_HOME': os.path.join(home, 'config')}
        if worker is not None:
            env['OSCAIRN_PLUGIN_WORKER'] = worker
        log = open(os.path.join(home, 'engine.log'), 'w+')
        process = subprocess.Popen([engine, '--socket', path, '--audio', 'null', '--buffer-frames', '128', '--startup-performance'], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            for _ in range(300):
                if os.path.exists(path) or process.poll() is not None:
                    break
                time.sleep(0.1)
            assert os.path.exists(path), 'the engine did not listen'
            node = rpc(path, 'graph.add', {'name': 'assets', 'path': fixture})['node']
            rpc(path, 'graph.connect', {'kind': 'audio', 'from': node, 'to': 4294967295})
            rpc(path, 'graph.commit')
            placed = any(w['node'] == node for w in rpc(path, 'engine.timing')['workers'])
            assert placed == (worker is None), '%s: the plugin is %s a worker' % (placement, 'in' if placed else 'not in')
            take = rpc(path, 'record.start')['take']
            time.sleep(0.5)
            rpc(path, 'record.stop', {'take': take})
            end = time.time() + 30
            while True:
                found = [t for t in rpc(path, 'record.takes')['takes'] if t['take'] == take]
                if found and found[0]['state'] in ('done', 'failed') or time.time() > end:
                    break
                time.sleep(0.05)
            assert found and found[0]['state'] == 'done', found
            loudest = peak(os.path.join(found[0]['folder'], 'Device outputs.wav'))
            assert loudest > 0.1, '%s: the plugin resolved its asset and is heard: peak %g' % (placement, loudest)
            assert process.poll() is None, 'the engine still runs'
        finally:
            process.terminate()
            process.wait(30)
            log.seek(0)
            output = log.read()
            if sys.exc_info()[0]:
                print(output)


heard('in a worker', None)
heard('in the engine', '')
print('ok: the engine on the Rust Session resolves its plugins\' sound assets, in a worker and in the engine')
