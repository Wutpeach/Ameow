"""No keys, native tools, release assets or network required."""
import json
import os
import stat
import tempfile
import unittest
from pathlib import Path
from zipfile import ZipFile, ZipInfo

import stage_offline as offline


class OfflineInputs(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)

    def test_platform_extractor_is_closed_and_pinned(self):
        # Exercises transport only. A syntactically sized placeholder is not a signature.
        for platform, name in offline.EXTRACTOR.items():
            source = self.root / platform
            source.mkdir()
            binary = source / name
            binary.write_bytes(b'inert test bytes')
            asset = offline.record(binary)
            manifest = {platform: dict(size=asset['bytes'], sha256=asset['sha256'])}
            (source / 'extractor-v1.json').write_text(json.dumps(manifest))
            signature = source / 'extractor-v1.json.sig'
            signature.write_bytes(bytes(64))
            pins = {f.name: offline.record(f) for f in source.iterdir()}
            dest = self.root / (platform + '-copy')
            offline.extractor(source, dest, platform, pins)
            if platform == 'macos' and os.name == 'posix':
                self.assertEqual(stat.S_IMODE((dest / name).stat().st_mode), 0o755)
                self.assertFalse((dest / signature.name).stat().st_mode & 0o111)
            self.assertEqual({f.name: offline.record(f) for f in dest.iterdir()}, pins)
            signature.write_bytes(bytes(63))
            with self.assertRaises(ValueError):
                offline.extractor(source, self.root / (platform + '-short'), platform, pins)
            signature.write_bytes(bytes(64))
            binary.write_bytes(b'wrong test bytes')
            with self.assertRaises(ValueError):
                offline.extractor(source, self.root / (platform + '-changed'), platform, pins)
            (source / 'public.key').write_bytes(b'unexpected')
            with self.assertRaisesRegex(ValueError, 'Wrong extractor inputs'):
                offline.extractor(source, self.root / (platform + '-extra'), platform, pins)

    def test_input_links_are_rejected(self):
        target = self.root / 'source'
        target.mkdir()
        link = self.root / 'extractor'
        try:
            link.symlink_to(target, target_is_directory=True)
        except OSError as error:
            self.skipTest(str(error))
        with self.assertRaisesRegex(ValueError, 'regular directory'):
            offline.extractor(link, self.root / 'copy', 'macos', {})
        binary = target / 'binary'
        binary.write_bytes(b'fixture')
        alias = target / 'alias'
        alias.symlink_to(binary)
        with self.assertRaisesRegex(ValueError, 'regular input'):
            offline.record(alias)

    def test_final_zip_must_preserve_signed_resource_bytes(self):
        member = 'extractor/' + offline.EXTRACTOR['macos']
        binary = self.root / 'reference'
        binary.write_bytes(b'good')
        receipt = self.root / 'report.json'
        receipt.write_text(json.dumps(dict(version='1.0.0', files=[dict(path=member, **offline.record(binary))])))
        archive = self.root / 'fixture.zip'
        def write(data, mode=0o755):
            with ZipFile(archive, 'w') as package:
                info = ZipInfo('Ameow.app/Contents/Resources/AmeowOffline/1.0.0/' + member)
                info.create_system = 3
                info.external_attr = (stat.S_IFREG | mode) << 16
                package.writestr(info, data)
        write(b'good')
        offline.verify_zip(archive, receipt)
        self.assertEqual(offline.record(archive), json.loads(receipt.read_text())['archive'])
        for mode in (0o644, 0o4755):
            write(b'good', mode)
            with self.assertRaisesRegex(ValueError, 'executable regular file'):
                offline.verify_zip(archive, receipt)
        write(b'evil')
        with self.assertRaisesRegex(ValueError, 'changed offline member'):
            offline.verify_zip(archive, receipt)
        write(b'good')
        with ZipFile(archive, 'a') as package:
            link = ZipInfo('Ameow.app/Contents/Resources/AmeowOffline/1.0.0/extractor/')
            link.create_system = 3
            link.external_attr = (stat.S_IFLNK | 0o755) << 16
            package.writestr(link, b'elsewhere')
        with self.assertRaisesRegex(ValueError, 'Invalid offline ZIP directory'):
            offline.verify_zip(archive, receipt)


if __name__ == '__main__':
    unittest.main()
