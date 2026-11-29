"""Run on Mac with managed CPython 3.13; synthetic programs, no runtime/network inputs."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

DRIVER = Path(__file__).with_name('cancellation_macos.py').read_text()


@unittest.skipUnless(sys.platform == 'darwin' and sys.version_info >= (3, 13),
                     'requires actual Mac CPython 3.13 driver surface')
class FailedSettlementTests(unittest.TestCase):
    def run_driver(self, program, trusted=True):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        directory = Path(root.name)
        source = directory / 'owned.py'
        source.write_text(program)
        tools = [sys.executable] if trusted else []
        child = subprocess.Popen([sys.executable, '-I', '-B', '-c', DRIVER,
                                  'fresh', json.dumps(tools), str(source)],
                                 cwd=directory, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        stdout, stderr = child.communicate(timeout=20)
        path = directory / 'transfer-failure.json'
        receipt = json.loads(path.read_text()) if path.exists() else None
        return directory, child, receipt, stdout, stderr

    def test_failed_exit_waits_for_owned_child_thread_and_exit_callback(self):
        root, child, receipt, _, _ = self.run_driver('''
import atexit, pathlib, subprocess, sys, threading, time
atexit.register(lambda: pathlib.Path('callback.txt').write_text('finished'))
worker = threading.Thread(target=lambda: time.sleep(0.1))
worker.start()
child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(0.2)'])
raise SystemExit(1)
''')
        self.assertEqual(child.returncode, 1)
        self.assertEqual(receipt['root_pid'], child.pid)
        self.assertEqual((receipt['nonce'], receipt['kind'], receipt['exit_code']), ('fresh', 'failed', 1))
        self.assertTrue(all(receipt[key] for key in ('work_creation_closed', 'workers_joined', 'direct_children_waited')))
        self.assertEqual((root / 'callback.txt').read_text(), 'finished')
        self.assertEqual(len(receipt['reaped']), 1)
        self.assertFalse((root / 'media.info.json').exists())

    def test_unleased_spawn_does_not_get_a_failure_receipt(self):
        _, child, receipt, _, _ = self.run_driver('''
import subprocess, sys
subprocess.run([sys.executable, '-c', 'pass'], check=True)
raise SystemExit(1)
''', trusted=False)
        self.assertEqual(child.returncode, 1)
        self.assertIsNone(receipt)

    def test_exit_callback_cannot_start_work_then_claim_closure(self):
        _, child, receipt, _, _ = self.run_driver('''
import atexit, subprocess, sys
def late():
    try:
        subprocess.Popen([sys.executable, '-c', 'pass'])
    except RuntimeError:
        pass
atexit.register(late)
raise SystemExit(1)
''')
        self.assertEqual(child.returncode, 1)
        self.assertIsNone(receipt)

    def test_raw_fork_taints_even_after_waitpid(self):
        _, child, receipt, _, _ = self.run_driver('''
import os
pid = os.fork()
if pid == 0:
    os._exit(0)
os.waitpid(pid, 0)
raise SystemExit(1)
''')
        self.assertEqual(child.returncode, 1)
        self.assertIsNone(receipt)


if __name__ == '__main__':
    unittest.main(verbosity=2)
