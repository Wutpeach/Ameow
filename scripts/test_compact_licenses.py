"""Checks preservation of legal words and rejection of corrupt source material."""
import json
import hashlib
from html import unescape
import copy
from pathlib import Path
import re
import shutil
import tempfile
import unittest

import compact_licenses as notices
import package_notices as offline


class CompactLicenses(unittest.TestCase):
    def test_distribution_material_hashes_match_shipped_sources(self):
        materials = json.loads((notices.ROOT / 'distribution/license-inputs.json').read_text('utf-8'))
        for material in materials['materials']:
            with self.subTest(source=material['source']):
                self.assertEqual(hashlib.sha256((notices.ROOT / material['source']).read_bytes()).hexdigest(),
                                 material['sha256'].lower())

    def test_single_offline_page_restores_legal_words_and_links(self):
        for platform in ('windows', 'macos'):
            with self.subTest(platform=platform), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                offline.stage(platform, notices.ROOT, root)
                folder = root / 'licenses'
                expected = {'Ameow-MIT.txt'} if platform == 'macos' else {offline.INDEX, 'license-inputs.json'}
                self.assertEqual({p.name for p in folder.iterdir()}, expected | {offline.HTML})
                page = (folder / offline.HTML).read_text('utf8')
                ids = re.findall(r' id=([\w-]+)>', page)
                self.assertEqual(len(ids), len(set(ids)))
                self.assertFalse(set(re.findall(r'href="#([\w-]+)"', page)) - set(ids))
                self.assertNotRegex(page, r'<script|<iframe|<img|rust-notices\.txt')
                self.assertIn('aria2 1.37.0', page)
                self.assertIn('Version 2, June 1991', page)
                self.assertEqual('Version 3, 29 June 2007' in page, platform == 'windows')
                self.assertEqual('cbindgen@' in page, platform == 'macos')
                self.assertNotIn('CPython 3.13.18 bundled pip', page)
                blocks = dict(re.findall(r'<h3 id=(\w+)>.*?</h3><pre>(.*?)</pre>', page, re.S))

                def expand(body):
                    return unescape(re.sub(r'<a href="#(\w+)">[^<]+</a>', lambda m: blocks[m[1]], body))

                texts = offline.split_texts(notices.generate().decode())[1]
                if platform == 'macos':
                    texts.update(offline.split_texts((notices.ROOT / offline.MAC).read_text('utf8'))[1])
                companion = (notices.ROOT / offline.EXTRACTOR).read_text('utf8')
                index, extra = companion.split('\nE1\n==\n')
                texts['E1'], texts['E2'] = extra.split('\nutf_types 1.0.0 / COPYRIGHT\nE2\n==\n')
                section = page.split('<h2 id=extractor>')[1].split('</pre>')[0]
                self.assertIn('Ameow Extractor 0.1.1', section)
                self.assertEqual(re.findall(r'href="#([TE]\d+)"', section),
                                 re.findall(r'(?m)^  .+: ([TE]\d+)$', index))
                self.assertTrue({'E1', 'E2'} <= blocks.keys())
                for key in set(blocks) & set(texts):
                    self.assertEqual(notices.words(expand(blocks[key])), notices.words(texts[key]), key)
                self.assertEqual(len(set(blocks) & set(texts)), 274 if platform == 'macos' else 269)
                rendered = notices.words(unescape(page))
                for _, clause in offline.shared_terms(texts).values():
                    self.assertEqual(rendered.count(notices.words(clause)), 1)
                if platform == 'windows':
                    aria = (notices.ROOT / offline.ARIA).read_text('utf8')
                    for i, source in enumerate(re.split(r'(?m)^## .+\n', aria)[1:]):
                        self.assertEqual(notices.words(expand(blocks[f'a{i}'])), notices.words(source))

    def test_notice_text_is_not_active_markup(self):
        self.assertEqual(offline.compact('<script>&', {}), '&lt;script&gt;&amp;')
        with self.assertRaises(ValueError):
            offline.external('javascript:alert(1)', 'source')

    def test_mac_rejects_modified_runtime_material(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for inventory in ['distribution/license-inputs.json', 'distribution/macos-license-inputs.json']:
                for source in [inventory] + [m['source'] for m in json.loads(
                        (notices.ROOT / inventory).read_bytes())['materials']]:
                    (root / source).parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(notices.ROOT / source, root / source)
            (root / 'src/download/macos-runtime-licenses.txt').write_bytes(b'changed')
            with self.assertRaisesRegex(ValueError, 'hash mismatch'):
                offline.stage('macos', root, root)

    def test_repinning_lock_cannot_hide_changed_package_or_license_archive_sources(self):
        inputs = json.loads((notices.ROOT / notices.INPUTS).read_text())
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for source in [notices.INPUTS, 'Cargo.lock'] + [r['path'] for r in inputs['sources']]:
                destination = root / source
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(notices.ROOT / source, destination)
            original = json.loads((root / notices.INVENTORY).read_text('utf-8'))
            for field in ['registrySource', 'cargoLockChecksum', 'archiveSha256']:
                with self.subTest(field=field):
                    inventory = copy.deepcopy(original)
                    package = next(p for p in inventory['packages']
                                   if any(t['source']['kind'] == 'locked-crate' for t in p['texts']))
                    if field == 'archiveSha256':
                        package['texts'][0]['source'][field] = '0' * 64
                    else:
                        package[field] = 'changed'
                    raw = json.dumps(inventory).encode('utf-8')
                    (root / notices.INVENTORY).write_bytes(raw)
                    for record in inputs['sources']:
                        if record['path'] == notices.INVENTORY:
                            record['sha256'] = hashlib.sha256(raw).hexdigest()
                    (root / notices.INPUTS).write_text(json.dumps(inputs), encoding='utf-8')
                    with self.assertRaises(ValueError):
                        notices.generate(root)

    def test_graph_rejects_missing_extra_or_changed_declarations_and_sources(self):
        source = 'registry+https://github.com/rust-lang/crates.io-index'
        inventory = {'packages': [{'name': 'dependency', 'version': '1.0.0',
                                  'registrySource': source, 'licenseExpression': 'MIT'}]}
        metadata = {'resolve': {'root': 'app'}, 'packages': [
            {'id': 'app', 'name': 'app', 'version': '1.0.0'},
            {'name': 'dependency', 'version': '1.0.0', 'source': source, 'license': 'MIT'},
        ]}
        tree = 'app v1.0.0|MIT\ndependency v1.0.0|MIT\n'
        notices.check_graph(inventory, tree, metadata)
        for changed in [tree.replace('dependency v1.0.0|MIT\n', ''),
                        tree + 'extra v1.0.0|MIT\n',
                        tree.replace('dependency v1.0.0|MIT', 'dependency v1.0.0|GPL-3.0-only')]:
            with self.subTest(tree=changed), self.assertRaises(ValueError):
                notices.check_graph(inventory, changed, metadata)
        metadata['packages'][1]['source'] = 'git+https://example.test/changed'
        with self.assertRaises(ValueError):
            notices.check_graph(inventory, tree, metadata)

    def test_checked_output_reproduces_all_original_terms_and_source_mappings(self):
        self.assertEqual(notices.generate(), (notices.ROOT / notices.OUTPUT).read_bytes())

    def test_identical_texts_are_shared_but_distinct_copyrights_are_retained(self):
        texts = notices.Texts()
        first = texts.add('Copyright One\n\nPermission is granted.\n\nNo warranty.')
        second = texts.add('Copyright Two\n\nPermission\nis granted.\n\nNo warranty.')
        self.assertNotEqual(first, second)
        self.assertEqual(first, texts.add('Copyright One\nPermission is granted. No warranty.'))
        self.assertEqual(len(texts.texts), 2)
        output = texts.render()
        self.assertIn('Copyright One', output)
        self.assertIn('Copyright Two', output)
        self.assertEqual(output.count('Permission is granted.'), 2)

    def test_original_corruption_cannot_be_silently_accepted(self):
        inputs = json.loads((notices.ROOT / notices.INPUTS).read_text())
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for source in [notices.INPUTS, 'Cargo.lock'] + [r['path'] for r in inputs['sources']]:
                destination = root / source
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(notices.ROOT / source, destination)
            target = root / inputs['sources'][1]['path']
            target.write_bytes(target.read_bytes().replace(b'Permission', b'FORBIDDEN', 1))
            with self.assertRaisesRegex(ValueError, 'Input changed:'):
                notices.generate(root)

    def test_original_body_anchor_and_unexpected_html_fail_closed(self):
        package = {'texts': [{'sha256': 'a' * 64}]}
        with self.assertRaisesRegex(ValueError, 'Original license hash mismatch:'):
            notices.dependency_bodies(b'===== SHA256 ' + b'a' * 64 + b' =====\n\nchanged', [package])
        parser = notices.StandardLibrary(notices.Texts())
        with self.assertRaisesRegex(ValueError, 'Unexpected standard-library tag:'):
            parser.feed('<body><script>changed</script></body>')

    def test_lock_checkout_line_endings_preserve_output_but_content_changes_fail(self):
        inputs = json.loads((notices.ROOT / notices.INPUTS).read_text())
        expected = notices.generate()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for source in [notices.INPUTS, 'Cargo.lock'] + [r['path'] for r in inputs['sources']]:
                destination = root / source
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(notices.ROOT / source, destination)
            lock = root / 'Cargo.lock'
            lf = lock.read_bytes().replace(b'\r\n', b'\n')
            for representation in [lf, lf.replace(b'\n', b'\r\n')]:
                lock.write_bytes(representation)
                self.assertEqual(notices.generate(root), expected)
            tampered = lf.replace(b'version = "', b'version = "tampered-', 1)
            self.assertNotEqual(tampered, lf)
            lock.write_bytes(tampered)
            with self.assertRaisesRegex(ValueError, 'Cargo.lock changed;'):
                notices.generate(root)


if __name__ == '__main__':
    unittest.main()
