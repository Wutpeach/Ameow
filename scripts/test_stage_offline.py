"""No keys, native tools, release assets or network required."""
import json
import os
import stat
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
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

    def test_single_pinned_html_beside_archives(self):
        (self.root / 'Cargo.toml').write_text('version = "0.6.0"')
        (self.root / 'distribution').mkdir()
        config = self.root / 'distribution/offline-inputs.json'
        for platform, binary in offline.EXTRACTOR.items():
            source = self.root / platform
            parser = source / 'extractor'
            parser.mkdir(parents=True)
            (parser / binary).write_bytes(b'inert')
            asset = offline.record(parser / binary)
            (parser / 'extractor-v1.json').write_text(json.dumps({
                platform: dict(size=asset['bytes'], sha256=asset['sha256'])}))
            (parser / 'extractor-v1.json.sig').write_bytes(bytes(64))
            names = ['yt-dlp', 'deno', 'ffmpeg']
            if platform == 'macos': names += ['python', 'ffprobe']
            tools = []
            for name in names:
                path = source / (name + '.artifact')
                path.write_bytes(name.encode())
                tools.append(dict(name=name, version='1', license='test', source='', url='', **offline.record(path)))
            catalog = self.root / offline.CATALOGS[platform]
            catalog.parent.mkdir(parents=True)
            aria = dict(name='aria2', url='bundle://aria2c.' + ('zip' if platform == 'windows' else 'tgz'))
            catalog.write_text(json.dumps(dict(components=tools + [aria])))
            page = source / offline.SUPPLEMENT
            page.write_text('<a href="deno.artifact">Deno</a>')
            pins = dict(version='0.6.0', supplement=offline.record(page),
                        artifacts={x['name']: x['sha256'] for x in tools},
                        extractor={f.name: offline.record(f) for f in parser.iterdir()})
            dest = self.root / (platform + '-copy') / '0.6.0'
            with patch.object(offline, 'ROOT', self.root):
                config.write_text(json.dumps({platform: None}))
                with self.assertRaisesRegex(ValueError, 'Missing corresponding'):
                    offline.stage(platform, source, dest, '0.6.0', False)
                self.assertFalse(dest.exists())
                config.write_text(json.dumps({platform: pins}))
                report = offline.stage(platform, source, dest, '0.6.0', False)
                expected = {offline.SUPPLEMENT} | {n + '.artifact' for n in names}
                expected.update('extractor/' + n for n in pins['extractor'])
                self.assertEqual({f['path'] for f in report['files']}, expected)
                page.write_text('<a href="../old/deno.artifact">Deno</a>')
                with self.assertRaisesRegex(ValueError, 'Unpinned'):
                    offline.stage(platform, source, source / 'bad/0.6.0', '0.6.0', False)
                with self.assertRaisesRegex(ValueError, 'outside'):
                    offline.check_links(page, {'deno.artifact'})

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
