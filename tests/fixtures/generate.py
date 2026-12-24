"""Generate original, non-private PDF/EPUB fixtures. Requires Python cairo."""
from pathlib import Path
import cairo,zipfile
import sys
root=Path(sys.argv[1]) if len(sys.argv)>1 else Path('/tmp/readero-build/fixtures');root.mkdir(parents=True,exist_ok=True)
surface=cairo.PDFSurface(str(root/'reading.pdf'),595,842)
ctx=cairo.Context(surface)
for page in range(8):
 ctx.set_source_rgb(1,1,1);ctx.paint();ctx.set_source_rgb(.17,.22,.18);ctx.select_font_face('serif');ctx.set_font_size(26);ctx.move_to(60,90);ctx.show_text(f'The reading practice / {page+1}')
 ctx.set_font_size(13)
 for i in range(28):
  ctx.move_to(60,140+i*21);ctx.show_text(f'Passage {page+1}.{i+1}: A quiet page leaves room for careful reading.')
 ctx.show_page()
surface.finish()
ns='http://www.w3.org/1999/xhtml'
with zipfile.ZipFile(root/'reading.epub','w') as z:
 z.writestr('mimetype','application/epub+zip')
 z.writestr('META-INF/container.xml','<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
 manifest='<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>'
 spine='';nav=''
 for n in range(12):
  name=f'chapter-{n}.xhtml';manifest+=f'<item id="c{n}" href="{name}" media-type="application/xhtml+xml"/>';spine+=f'<itemref idref="c{n}"/>';nav+=f'<li><a href="{name}">Chapter {n+1}</a></li>'
  paras=''.join(f'<p id="p{i}">Passage {n+1}.{i+1}. A reader follows a thought across the page. The shape of a paragraph changes with the window; the words and their place in the document remain. Good reading rewards attention, curiosity, and a little room to think.</p>' for i in range(10))
  z.writestr(name,f'<html xmlns="{ns}"><head><title>Chapter {n+1}</title></head><body><h1>Chapter {n+1}</h1>{paras}<pre>let reading = comfortable;\nreturn reading;</pre></body></html>')
 z.writestr('package.opf',f'<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">readero-fixture</dc:identifier><dc:title>The reading practice</dc:title><dc:language>en</dc:language></metadata><manifest>{manifest}</manifest><spine>{spine}</spine></package>')
 z.writestr('nav.xhtml',f'<html xmlns="{ns}" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol>{nav}</ol></nav></body></html>')
print('Created synthetic PDF and 12-section EPUB fixtures')

# Authored execution and automatic network access must remain disabled.
with zipfile.ZipFile(root / 'reading.epub') as source, zipfile.ZipFile(root / 'adversarial.epub', 'w') as target:
    for item in source.infolist():
        data = source.read(item.filename)
        if item.filename.startswith('chapter-'):
            text = data.decode()
            payload = """<script>document.documentElement.dataset.authored='yes';
window.webkit?.messageHandlers?.readero?.postMessage('{"type":"external","href":"https://example.com"}');</script>
<img src="http://127.0.0.1:8769/tracker" onerror="document.documentElement.dataset.authored='yes'"/>
<iframe src="file:///etc/passwd"></iframe><form action="http://127.0.0.1:8769/form"><input name="probe"/></form>"""
            text = text.replace('<body>', '<body onload="document.documentElement.dataset.authored=\'yes\'">' + payload)
            data = text.encode()
        target.writestr(item, data)
print('Created adversarial EPUB fixture')

# Mixed portrait/landscape dimensions exercise page-coordinate restoration.
surface = cairo.PDFSurface(str(root / 'mixed.pdf'), 595, 842)
ctx = cairo.Context(surface)
for page, (width, height) in enumerate([(595,842),(842,595),(420,640),(1000,720)] * 2):
    surface.set_size(width, height)
    ctx.set_source_rgb(1, 1, 1); ctx.paint()
    ctx.set_source_rgb(.17, .22, .18); ctx.select_font_face('serif')
    ctx.set_font_size(22); ctx.move_to(40, 75); ctx.show_text(f'Mixed reading page {page + 1}')
    ctx.set_font_size(11)
    for line in range(int((height - 130) / 22)):
        ctx.move_to(40, 120 + line * 22)
        ctx.show_text(f'Reading passage {page+1}.{line+1}: Keep the same point in view.')
    ctx.show_page()
surface.finish()
print('Created mixed-dimension PDF fixture')

# A valid reflowable publication whose first spine item has no HTML body.
with zipfile.ZipFile(root / 'reading.epub') as source, zipfile.ZipFile(root / 'svg-cover.epub', 'w') as target:
    for item in source.infolist():
        data = source.read(item.filename)
        if item.filename == 'package.opf':
            data = data.decode().replace('<manifest>', '<manifest><item id="cover" href="cover.svg" media-type="image/svg+xml"/>').replace('<spine>', '<spine><itemref idref="cover"/>').encode()
        target.writestr(item, data)
    target.writestr('cover.svg', '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="1600"><rect width="400" height="1600" fill="#40684b"/><circle cx="200" cy="1200" r="100" fill="#f5efdf"/></svg>')
print('Created standalone SVG cover EPUB fixture')

# Irregularities found in ordinary books: front matter shorter than a window, a
# publisher stylesheet sized by the viewport, a literal percent in a file name,
# a chapter missing from the archive and a spine entry that names nothing.
with zipfile.ZipFile(root / 'reading.epub') as source, zipfile.ZipFile(root / 'irregular.epub', 'w') as target:
    front = ['Title', 'Copyright', 'For my parents', 'Epigraph']
    link = '<link rel="stylesheet" type="text/css" href="style.css"/>'
    for item in source.infolist():
        data = source.read(item.filename)
        if item.filename == 'chapter-3.xhtml':
            continue
        if item.filename.startswith('chapter-'):
            data = data.decode().replace('</title>', '</title>' + link, 1).encode()
        if item.filename in ('package.opf', 'nav.xhtml'):
            data = data.decode().replace('chapter-5.xhtml', '100%25%20real.xhtml').encode()
        if item.filename == 'chapter-5.xhtml':
            item.filename = '100% real.xhtml'
        if item.filename == 'package.opf':
            pages = ''.join(f'<item id="f{n}" href="front-{n}.xhtml" media-type="application/xhtml+xml"/>' for n in range(len(front)))
            spine = ''.join(f'<itemref idref="f{n}"/>' for n in range(len(front)))
            data = data.decode().replace('<manifest>', '<manifest><item id="style" href="style.css" media-type="text/css"/>' + pages).replace(
                '<spine><itemref idref="c0"/>', '<spine><itemref idref="c0"/><itemref idref="nothing"/>' + spine).encode()
        target.writestr(item, data)
    for n, text in enumerate(front):
        target.writestr(f'front-{n}.xhtml', f'<html xmlns="{ns}"><head><title>{text}</title>{link}</head><body><p>{text}</p></body></html>')
    target.writestr('style.css', 'h1 { height: 100vh; margin: 2em 0; font-variant: small-caps } p { font-size: 16px }')
print('Created irregular EPUB fixture')

# EPUB 2 uses NCX navigation and a spine toc attribute, rather than EPUB 3 nav.
with zipfile.ZipFile(root / 'reading.epub') as source, zipfile.ZipFile(root / 'reading-epub2.epub', 'w') as target:
    for item in source.infolist():
        if item.filename == 'nav.xhtml':
            continue
        data = source.read(item.filename)
        if item.filename == 'package.opf':
            data = data.decode().replace('version="3.0"', 'version="2.0"').replace(
                '<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>',
                '<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>').replace(
                '<spine>', '<spine toc="ncx">').encode()
        target.writestr(item, data)
    points = ''.join(f'<navPoint id="c{n}" playOrder="{n+1}"><navLabel><text>Chapter {n+1}</text></navLabel><content src="chapter-{n}.xhtml"/></navPoint>' for n in range(12))
    target.writestr('toc.ncx', f'<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><head><meta name="dtb:uid" content="readero-fixture"/></head><docTitle><text>The reading practice</text></docTitle><navMap>{points}</navMap></ncx>')
print('Created EPUB 2 / NCX fixture')

# Keep stress inputs separate from the ordinary eight-page PDF. The scanned
# fixture contains original raster pages, without a hidden text/OCR layer.
for name, count, raster in [('large.pdf', 1200, False), ('scanned.pdf', 80, True)]:
    surface = cairo.PDFSurface(str(root / name), 595, 842)
    output = cairo.Context(surface)
    for page in range(count):
        image = cairo.ImageSurface(cairo.FORMAT_RGB24, 1240, 1754) if raster else None
        ctx = cairo.Context(image) if image else output
        if image:
            ctx.scale(1240 / 595, 1754 / 842)
        ctx.set_source_rgb(1, 1, 1); ctx.paint()
        ctx.set_source_rgb(.17, .22, .18); ctx.select_font_face('serif')
        ctx.set_font_size(24); ctx.move_to(45, 85)
        ctx.show_text(f'Reading stress fixture / {page + 1}')
        ctx.set_font_size(12)
        for line in range(30):
            ctx.move_to(45, 130 + line * 21)
            ctx.show_text(f'Passage {page+1}.{line+1}: A quiet page leaves room for reading.')
        if image:
            output.save()
            output.scale(595 / 1240, 842 / 1754)
            output.set_source_surface(image); output.paint()
            output.restore()
        output.show_page()
    surface.finish()
print('Created 1,200-page text and 80-page scanned PDF stress fixtures')

# Cairo cannot write these, so the PDF is assembled by hand: page labels that
# differ from page numbers, pages of several sizes, an outline, links of every
# kind Readero follows, and text whose accents are separate characters. Every
# page has a square in a color of its own around the point 200, 300 from its top
# left corner, so that a check can see where a page is instead of asking Papers.
def structured_pdf(path):
    sizes = [(595, 842), (842, 595), (420, 640), (1000, 720)] * 2
    objects = []

    def add(body):
        objects.append(body if isinstance(body, bytes) else body.encode())
        return len(objects)

    catalog, tree = add(b''), add(b'')
    # Code X stands for e followed by a combining acute accent.
    unicode_map = b"""/CIDInit /ProcSet findresource begin 12 dict begin begincmap
/CMapName /Readero def /CMapType 2 def 1 begincodespacerange <00> <FF> endcodespacerange
1 beginbfrange <20> <57> <0020> endbfrange 1 beginbfchar <58> <00650301> endbfchar
1 beginbfrange <59> <7E> <0059> endbfrange endcmap end end"""
    stream = add(b'<< /Length %d >> stream\n' % len(unicode_map) + unicode_map + b'\nendstream')
    font = add(f'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode {stream} 0 R >>')
    first = len(objects) + 1
    pages = [first + n * 2 for n in range(len(sizes))]
    links = [
        ('dest', f'/Dest [{pages[4]} 0 R /XYZ 0 500 null]'),
        ('uri', '/A << /S /URI /URI (https://example.com/) >>'),
        ('next', '/A << /S /Named /N /NextPage >>'),
        ('last', '/A << /S /Named /N /LastPage >>'),
    ]
    for n, (width, height) in enumerate(sizes):
        lines = [f'Structured reading page {n + 1}'] + [
            f'Line {n + 1}.{i + 1}: Keep the same point in view.' for i in range((height - 200) // 22)]
        if n == 0:
            lines[1:5] = ['Go to the fifth page', 'Visit the website', 'Next page', 'Last page']
        if n == 2:
            lines[3] = 'The cafX is rXsumX.'
        if n == 5:
            lines[4] = 'A cartography of quiet reading.'
        if n == 6:
            # Words that occur twice, the second time cut off by the page's end.
            lines[1:4] = ['A target and other material', 'Reading with care-', 'ful attention']
            lines[-1] = 'A target'
        text = 'BT /F 12 Tf 22 TL 40 %d Td ' % (height - 75) + ' '.join(f'({line}) Tj T*' for line in lines) + ' ET'
        text += f' {200 / 255} {(20 * n + 20) / 255} {60 / 255} rg 195 {height - 305} 10 10 re f'
        annotations = ''
        if n == 0:
            annotations = '/Annots [' + ' '.join(
                f'<< /Type /Annot /Subtype /Link /Border [0 0 0] /Rect [38 {height - 102 - i * 22} 200 {height - 84 - i * 22}] {target} >>'
                for i, (_, target) in enumerate(links)) + ']'
        add(f'<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 {width} {height}] /Contents {pages[n] + 1} 0 R '
            f'/Resources << /Font << /F {font} 0 R >> >> {annotations} >>')
        add(f'<< /Length {len(text)} >> stream\n{text}\nendstream')
    root = len(objects) + 1
    # Preface; Part one > Chapter one.
    add(f'<< /Type /Outlines /First {root + 1} 0 R /Last {root + 2} 0 R /Count 3 >>')
    add(f'<< /Title (Preface) /Parent {root} 0 R /Next {root + 2} 0 R /Dest [{pages[0]} 0 R /Fit] >>')
    add(f'<< /Title (Part one) /Parent {root} 0 R /Prev {root + 1} 0 R /First {root + 3} 0 R /Last {root + 3} 0 R '
        f'/Count 1 /Dest [{pages[2]} 0 R /Fit] >>')
    add(f'<< /Title (Chapter one) /Parent {root + 2} 0 R /Dest [{pages[4]} 0 R /XYZ 0 500 null] >>')
    objects[tree - 1] = (f'<< /Type /Pages /Count {len(sizes)} /Kids [' + ' '.join(f'{p} 0 R' for p in pages) + '] >>').encode()
    # Labels run i, ii, 1, 2, ... so label 3 is the fifth page.
    objects[catalog - 1] = (f'<< /Type /Catalog /Pages {tree} 0 R /Outlines {root} 0 R '
                            '/PageLabels << /Nums [0 << /S /r >> 2 << /S /D >>] >> >>').encode()
    output, offsets = bytearray(b'%PDF-1.7\n'), []
    for number, body in enumerate(objects, 1):
        offsets.append(len(output))
        output += b'%d 0 obj\n' % number + body + b'\nendobj\n'
    start = len(output)
    output += b'xref\n0 %d\n0000000000 65535 f \n' % (len(objects) + 1)
    output += b''.join(b'%010d 00000 n \n' % offset for offset in offsets)
    output += b'trailer << /Size %d /Root %d 0 R >>\nstartxref\n%d\n%%%%EOF\n' % (len(objects) + 1, catalog, start)
    path.write_bytes(output)


structured_pdf(root / 'structured.pdf')
print('Created structured PDF fixture with labels, outline, links, and combining accents')
