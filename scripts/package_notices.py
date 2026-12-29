"""Render checked legal materials to one offline document. Uses system Python 3.9+."""
import argparse
import hashlib
from html import escape
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
HTML = 'THIRD_PARTY_NOTICES.html'
INDEX = 'THIRD_PARTY_NOTICES.md'
RUST = 'distribution/notices/rust-notices.txt'
EXTRACTOR = 'distribution/notices/Extractor-0.1.0.txt'
MAC = 'distribution/notices/rust-macos.txt'
ARIA = 'distribution/notices/aria2/windows-slim2.txt'
MAC_RUNTIME = 'src/download/macos-runtime-licenses.txt'
GPL = 'assets/runtime-GPL-3.0.txt'
FONT = 'assets/fonts/OFL.txt'
ICONS = 'distribution/notices/icon-licenses.txt'
HEADER = '''<!doctype html><html lang="en"><meta charset=utf-8>
<meta name=viewport content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none';style-src 'unsafe-inline';base-uri 'none'">
<title>Ameow · Third-party notices</title><style>
:root{color-scheme:light dark;--link:#17549d;--line:#8884;--mark:#fcf2cb}
@media(prefers-color-scheme:dark){:root{--link:#98caff;--mark:#41371e}}
body{font:15px/1.6 system-ui,"Microsoft YaHei",sans-serif;margin:3em auto;max-width:54em;padding:0 5% 4em;overflow-wrap:anywhere}
a{color:var(--link);text-underline-offset:3px}li a:first-child{color:inherit;font-weight:550;text-decoration:none}a:hover{text-decoration:underline}h1,h2{line-height:1.25}h2{margin-top:2em}
nav a{display:inline-block;margin:.25em 1em .25em 0}li{padding:.35em 0;border-bottom:1px solid var(--line)}
ul{list-style:none;padding:0}small{opacity:.8}pre{font:inherit;white-space:pre-wrap;margin:.5em 0 1.5em}
h3{margin:1em 0 0}h2:target,h3:target{background:var(--mark);scroll-margin-top:1em}body{scroll-margin-top:4em}
footer{position:fixed;bottom:1em;right:1em;background:Canvas;border:1px solid var(--line);border-radius:1em;padding:.3em .8em}
</style><body id=top><h1>Ameow · 第三方许可</h1>'''


def words(s):
    return ' '.join(s.split())


def link(target, label):
    return f'<a href="#{target}">{escape(label, quote=False)}</a>'


def external(url, label):
    if not url.startswith('https://'):
        raise ValueError(url)
    return f'<a href="{escape(url)}" rel=noreferrer>{escape(label, quote=False)}</a>'


def split_texts(source):
    index, raw = source.split('Complete license texts (shared only when all wording matches):')
    parts = re.split(r'(?m)^([TM]\d+)\n=+\n', raw)
    texts = dict(zip(parts[1::2], (v.strip() for v in parts[2::2])))
    if len(texts) != len(parts[1::2]) or not all(texts.values()):
        raise ValueError('Empty or duplicate text ID')
    return index, texts


def shared_terms(texts):
    # Only whole, verbatim clauses. Keep each original header, attribution and exception.
    apache = texts['T209']
    appendix = texts['T22'].split('APPENDIX:', 1)[1].split('Copyright [yyyy]', 1)[0]
    return {'T39': ('Apache / MIT', texts['T39']),
            'T206': ('Mozilla Foundation', texts['T206']),
            'T262': ('Rand', texts['T262']),
            'T41': ('MIT', texts['T41']),
            'T130': ('zlib', texts['T130']),
            'apache': ('Apache 2.0', apache[apache.index('TERMS AND CONDITIONS FOR USE'):]),
            'appendix': ('Apache 2.0 · Appendix', 'APPENDIX: ' + appendix.strip())}


def compact(body, terms):
    # Match whitespace as in compact_licenses.Texts. Every other character must agree.
    chunks = [body]
    for key, (title, text) in terms.items():
        pattern = r'\s+'.join(map(re.escape, text.split()))
        updated = []
        for part in chunks:
            if isinstance(part, tuple):
                updated.append(part)
                continue
            pieces = re.split(pattern, part)
            updated.append(pieces[0])
            for piece in pieces[1:]:
                updated.extend([(key, title), piece])
        chunks = updated
    if words(''.join(terms[c[0]][1] if isinstance(c, tuple) else c for c in chunks)) != words(body):
        raise ValueError('License text changed')
    return ''.join(link(*c) if isinstance(c, tuple) else escape(c, quote=False) for c in chunks)


def rust_section(materials, exclude):
    common, texts = split_texts(materials[RUST])
    packages = common.split('conservatively):\n', 1)[1].split('Original dependency source SHA256')[0]
    standard = common.split('Rust 1.100.1 standard library:')[1].strip()
    extra = ''
    if MAC in materials:
        index, mac = split_texts(materials[MAC])
        note, more = re.split(r'\n(?=\S+@[^ ]+ — )', index, maxsplit=1)
        packages += more
        extra = '<details><summary>Mac · Source notes</summary>' + escape(note[note.index('One offered'):].strip()) + '</details>'
        texts.update(mac)
    used = set()

    def ref(match):
        name, key = match.groups()
        if key not in texts:
            raise ValueError(f'Missing license body {key}')
        used.add(key)
        return link(key, name)

    rows = []
    titles = {}
    for record in re.split(r'\n(?=\S)', packages.strip()):
        head, *entries = record.splitlines()
        name, expression = head.split(' — ', 1)
        if name in exclude:
            continue
        links = []
        target = None
        for entry in entries:
            match = re.fullmatch(r'(.+): ([TM]\d+)', entry.strip())
            if match:
                target = target or match[2]
                titles.setdefault(match[2], match[1])
                links.append(ref(match))
            else:
                links.append(escape(entry.strip()))
        if not target:
            raise ValueError(f'Missing terms: {name}')
        rows.append((name, f'<li>{link(target, name)} <small>{escape(expression)}</small> · ' + ' · '.join(links)))
    result = ['<h2 id=rust>Rust packages · ' + str(len(rows)) + '</h2>', extra, '<ul>',
              *(line for _, line in sorted(rows)), '</ul><h2 id=std>Rust 1.100.1 · Standard library</h2>']
    standard = re.sub(r'(?m)^URL: \[(https://[^\]]+)\] \1$', r'URL: \1', standard)
    standard = re.sub(r'(?m)^URL: (https://\S+)$', lambda m: external(m[1], 'Source'),
                      escape(standard, quote=False))
    result.append('<pre>' + re.sub(r'(?m)^(License text|rust-standard-library-\S+): (T\d+)$', ref,
                                   standard) + '</pre>')
    index, e1 = materials[EXTRACTOR].split('\nE1\n==\n')
    body, e2 = e1.split('\nutf_types 1.0.0 / COPYRIGHT\nE2\n==\n')
    shared = re.findall(r'(?m)^  .+: (T\d+)$', index)
    unique = re.findall(r'(?m)^  .+: (E\d+)$', index)
    if (len(shared) != 72 or len(set(shared)) != 17 or sorted(unique) != ['E1', 'E2']
            or not body.strip() or not e2.strip()):
        raise ValueError('Incomplete Extractor notice references or texts')
    texts.update(E1=body.strip(), E2=e2.strip())
    index = re.sub(r'E1 和 E2 全文.*?一节。', '', index, flags=re.S)
    titles.update(E1='regex-syntax · Unicode', E2='utf_types · Copyright')
    index = index.split('\nregex-syntax 0.8.12 / src/unicode_tables/LICENSE-UNICODE')[0]
    result += ['<h2 id=extractor>Extractor</h2><pre>',
               re.sub(r'(?m)^  (.+): ([ET]\d+)$', ref, escape(index, quote=False)), '</pre>']
    terms = {k: v for k, v in shared_terms(texts).items() if not k.startswith('T') or k in used}
    for name, (title, body) in terms.items():
        result.append(f'<h3 id={name}>{title}</h3><pre>{escape(body, quote=False)}</pre>')
    for name, body in texts.items():
        if name in used and name not in terms:
            title = escape(titles.get(name, 'Notice'))
            result.append(f'<h3 id={name}>{title} · {name}</h3><pre>{compact(body, terms)}</pre>')
    return ''.join(result), terms


def render(platform, root=ROOT):
    mac = platform == 'macos'
    inventory = json.loads((root / 'distribution/license-inputs.json').read_bytes())
    inputs = inventory['materials']
    exclude = []
    if mac:
        extra = json.loads((root / 'distribution/macos-license-inputs.json').read_bytes())
        inputs = [item for item in inputs if not item.get('platform')] + extra['materials']
        exclude = extra['windowsOnly']
    required = {RUST, EXTRACTOR, FONT, ICONS, 'LICENSE', INDEX}
    required.update({MAC, MAC_RUNTIME, 'src/download/macos-runtime-notice-inputs.md'} if mac else {ARIA, GPL})
    materials = {}
    for item in inputs:
        name = item['source']
        if name not in required or name in materials:
            raise ValueError(f'Unexpected source: {name}')
        data = (root / name).read_bytes()
        if hashlib.sha256(data).hexdigest() != item['sha256'].lower():
            raise ValueError(f'License hash mismatch: {name}')
        # Extractor 0.1.0 refers to this exact Rust table. Reconcile IDs before repinning it.
        if name == RUST and item['sha256'].lower() != (
                '99cf31f94cf4aeba511d152ea1944fbc8c757f6469cb1c90f2815ab93cb816a5'):
            raise ValueError('Reconcile Extractor references with the new Rust notices first')
        if not data.strip() or b'\0' in data:
            raise ValueError(f'Invalid license text: {name}')
        materials[name] = data.decode().replace('\r\n', '\n')
    if materials.keys() != required:
        raise ValueError('Incomplete license inventory')

    runtime = 'src/download/macos-runtime-manifest.json' if mac else 'assets/runtime-manifest.json'
    components = json.loads((root / runtime).read_bytes())['components']
    aria, = [c for c in components if c['name'] == 'aria2']
    tools = []
    for component in components:
        if component is aria:
            continue
        if not component['url'].startswith('https://'):
            raise ValueError('Review bundled runtime licenses')
        tools.append(external(component['source'].split(';')[0], component['name'] + ' ' + component['version']))
    nav = [('rust', 'Rust packages'), ('std', 'Rust standard library'), ('font', 'JetBrains Mono'),
           ('icons', 'Icons'), ('aria', 'aria2'), ('tools', '按需下载 · Sources')]
    nav.append(('extractor', 'Extractor'))
    rust, terms = rust_section(materials, exclude)
    page = [HEADER, '<p>点击许可名查看条款。相同条款共用一份正文，各组件保留独立署名。<br>',
            'Select a license to read its terms. Use Ctrl/⌘ + F to find a component.</p>',
            '<nav>', *(link(key, title) for key, title in nav), '</nav>',
            '<footer>', link('top', '↑ 索引 · Index'), '</footer>',
            '<p><small>Ameow · MIT · ', 'macOS' if mac else 'Windows',
            ' · Includes build dependencies. Browser extension: browser-extension/LICENSES.txt.</small></p>',
            rust,
            '<h2 id=font>JetBrains Mono · OFL</h2><pre>', escape(materials[FONT], quote=False),
            '</pre><h2 id=icons>Icons</h2><pre>', compact(materials[ICONS], terms),
            '</pre><h2 id=aria>', external(aria['source'].split(';')[0], 'aria2 ' + aria['version']),
            ' · GPL-2.0-or-later</h2>']
    if mac:
        # CPython and pip are fetched separately. The last two sections belong to aria2.
        _, copying, authors = re.split(r'(?m)^===== aria2 1\.37\.0: [^\n]+ =====\n', materials[MAC_RUNTIME])
        page += ['<h3>GPL version 2</h3><pre>', escape(copying, quote=False),
                 '</pre><h3>AUTHORS</h3><pre>', escape(authors, quote=False), '</pre>']
    else:
        sections = re.split(r'(?m)^## (.+)\n', materials[ARIA])
        sections += ['GPL version 3', materials[GPL]]
        page.append('<nav>' + ''.join(link(f'a{i}', title) for i, title in enumerate(sections[1::2])) + '</nav>')
        for i, (title, body) in enumerate(zip(sections[1::2], sections[2::2])):
            page.append(f'<h3 id=a{i}>{escape(title)}</h3><pre>{compact(body, terms)}</pre>')
    page += ['<h2 id=tools>按需下载 · On-demand sources</h2>',
             '<p>Separate upstream downloads. External links require internet access.</p>',
             '<nav>', *tools, '</nav></body></html>']
    return ''.join(page).encode()


def stage(platform, root, destination):
    document = render(platform, root)
    folder = destination / 'licenses'
    folder.mkdir()
    (folder / HTML).write_bytes(document)
    if platform == 'macos':
        (folder / 'Ameow-MIT.txt').write_bytes((root / 'LICENSE').read_bytes())
        return
    # Published Windows consumers require both the separate MIT file and the Markdown entry.
    (destination / 'LICENSE').write_bytes((root / 'LICENSE').read_bytes())
    (folder / INDEX).write_bytes(f'[Ameow · 第三方许可 / Third-party notices]({HTML})\n'.encode())
    records = [{'destination': path, 'sha256': hashlib.sha256((destination / path).read_bytes()).hexdigest()}
               for path in ['LICENSE', 'licenses/' + INDEX, 'licenses/' + HTML]]
    (folder / 'license-inputs.json').write_bytes(json.dumps({'schema': 1, 'materials': records}).encode())


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('platform', choices=['windows', 'macos'])
    parser.add_argument('destination', type=Path)
    options = parser.parse_args()
    stage(options.platform, ROOT, options.destination)
