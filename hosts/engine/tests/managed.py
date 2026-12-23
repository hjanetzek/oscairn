#!/usr/bin/env python3
"""An engine started with --managed holds its socket's lease: a second one is refused while it runs, one that was killed
leaves a lock and a socket the next start takes over, another server's socket and a file that is no socket are left alone,
and it ends by itself once the UI that attached has released it. All on the null device, in fresh data and home folders.

    managed.py ENGINE
"""
import json
import os
import socket as sockets
import subprocess
import sys
import tempfile
import time

engine = sys.argv[1]

with tempfile.TemporaryDirectory() as home:
    path = os.path.join(home, 'run', 'engine.sock')
    os.mkdir(os.path.dirname(path), 0o700)
    env = {**os.environ, 'HOME': home, 'OSCAIRN_DATA_HOME': os.path.join(home, 'data'), 'OSCAIRN_CONFIG_HOME': os.path.join(home, 'config')}
    command = [engine, '--socket', path, '--audio', 'null', '--managed']

    def start():
        process = subprocess.Popen(command, env=env, stdout=subprocess.PIPE, text=True)
        assert process.stdout.readline() == f'oscairn-engine: listening on {path}\n', 'the engine did not listen'
        return process

    def refused(why):
        done = subprocess.run(command, env=env, capture_output=True, text=True, timeout=60)
        assert done.returncode == 1 and why in done.stderr, (why, done.returncode, done.stderr)

    first = start()
    try:
        assert open(path + '.lock').read() == f'{first.pid}\n', 'the lock names the engine'
        refused('Engine already running or starting: ')
        assert first.poll() is None, 'the first one goes on'
    finally:
        first.kill()
        first.wait(30)
    assert os.path.exists(path), 'a killed engine leaves its socket'

    second = start()
    try:
        with sockets.socket(sockets.AF_UNIX, sockets.SOCK_STREAM) as ui:
            ui.settimeout(30)
            ui.connect(path)
            replies = ui.makefile()
            for method in ('engine.attach', 'engine.release'):
                assert second.poll() is None, 'an engine a UI is attached to runs'
                ui.sendall((json.dumps({'jsonrpc': '2.0', 'id': method, 'method': method, 'params': {}}) + '\n').encode())
                reply = json.loads(replies.readline())
                assert reply['id'] == method and 'error' not in reply, reply
            assert second.wait(30) == 0, 'released, it ends'
    finally:
        second.kill()

    if os.path.exists(path):
        os.remove(path)
    with sockets.socket(sockets.AF_UNIX, sockets.SOCK_STREAM) as other:
        other.bind(path)
        other.listen()
        refused('A server already owns this endpoint: ')
        assert os.path.exists(path), "another server's socket stays"
    os.remove(path)
    with open(path, 'w') as f:
        f.write('mine')
    refused('Refusing to remove a non-socket endpoint: ')
    assert open(path).read() == 'mine', 'a file is left alone'
print('ok: one managed engine per socket, a stale socket taken over, nothing else removed, ended when released')
