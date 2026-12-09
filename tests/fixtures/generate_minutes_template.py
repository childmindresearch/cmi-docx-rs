#!/usr/bin/env python3
"""Rebuild minutes-template.docx without third-party packages."""

from pathlib import Path
import struct
import zlib
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo


W = 'http://schemas.openxmlformats.org/wordprocessingml/2006/main'
R = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships'
PKG = 'http://schemas.openxmlformats.org/package/2006/relationships'
CT = 'http://schemas.openxmlformats.org/package/2006/content-types'


def xml(content):
    return ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n' + content).encode()


def png_chunk(kind, data):
    return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))


def logo():
    # A 16 x 16 blue-and-white checkerboard, created specifically for this fixture.
    rows = []
    for y in range(16):
        pixels = [bytes((36, 80, 130)) if (x // 4 + y // 4) % 2 == 0 else bytes((245, 248, 251)) for x in range(16)]
        rows.append(b'\x00' + b''.join(pixels))
    return (b'\x89PNG\r\n\x1a\n'
            + png_chunk(b'IHDR', struct.pack('>IIBBBBB', 16, 16, 8, 2, 0, 0, 0))
            + png_chunk(b'IDAT', zlib.compress(b''.join(rows), 9))
            + png_chunk(b'IEND', b''))


def placeholder():
    return '<w:r><w:t>{{NA</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>ME}}</w:t></w:r>'


parts = {
    '[Content_Types].xml': xml(f'''<Types xmlns="{CT}">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Default Extension="png" ContentType="image/png"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
  <Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>
  <Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>
  <Override PartName="/word/footer2.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>
</Types>'''),
    '_rels/.rels': xml(f'''<Relationships xmlns="{PKG}">
  <Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/>
</Relationships>'''),
    'word/_rels/document.xml.rels': xml(f'''<Relationships xmlns="{PKG}">
  <Relationship Id="rIdStyles" Type="{R}/styles" Target="styles.xml"/>
  <Relationship Id="rIdHeader" Type="{R}/header" Target="header1.xml"/>
  <Relationship Id="rIdFooter" Type="{R}/footer" Target="footer1.xml"/>
  <Relationship Id="rIdFirstFooter" Type="{R}/footer" Target="footer2.xml"/>
  <Relationship Id="rIdImage" Type="{R}/image" Target="media/logo.png"/>
</Relationships>'''),
    'word/styles.xml': xml(f'''<w:styles xmlns:w="{W}">
  <w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
  <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>
</w:styles>'''),
    'word/document.xml': xml(f'''<w:document xmlns:w="{W}" xmlns:r="{R}"
    xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
    xmlns:fixture="urn:cmi-rs-docx:fixture" mc:Ignorable="fixture">
  <w:body>
    <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Meeting minutes</w:t></w:r></w:p>
    <w:p><w:r><w:t xml:space="preserve">Café — Attendees: </w:t></w:r>{placeholder()}<fixture:marker fixture:note="preserve-me"/></w:p>
    <w:p><w:r><w:t>Meeting held on the 21st of May.</w:t></w:r></w:p>
    <w:tbl>
      <w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="2400"/><w:gridCol w:w="3600"/></w:tblGrid>
      <w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>Agenda item</w:t></w:r></w:p></w:tc><w:tc><w:tcPr/><w:p><w:r><w:t>Project update</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>Owner</w:t></w:r></w:p></w:tc><w:tc><w:tcPr/><w:p><w:r><w:t>Alex Example</w:t></w:r></w:p></w:tc></w:tr>
    </w:tbl>
    <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Decisions</w:t></w:r></w:p>
    <w:p><w:r><w:t>Approve the project update.</w:t></w:r></w:p>
    <w:p><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0">
      <wp:extent cx="457200" cy="457200"/><wp:docPr id="1" name="Fixture logo" descr="Blue and white checkerboard"/>
      <a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">
        <pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="0" name="logo.png"/><pic:cNvPicPr/></pic:nvPicPr>
          <pic:blipFill><a:blip r:embed="rIdImage"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
          <pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="457200" cy="457200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>
        </pic:pic></a:graphicData></a:graphic>
    </wp:inline></w:drawing></w:r></w:p>
    <w:sectPr><w:headerReference w:type="default" r:id="rIdHeader"/><w:footerReference w:type="default" r:id="rIdFooter"/><w:footerReference w:type="first" r:id="rIdFirstFooter"/><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/><w:titlePg/></w:sectPr>
  </w:body>
</w:document>'''),
    'word/header1.xml': xml(f'''<w:hdr xmlns:w="{W}"><w:p><w:r><w:t xml:space="preserve">Minutes for </w:t></w:r>{placeholder()}</w:p></w:hdr>'''),
    'word/footer1.xml': xml(f'''<w:ftr xmlns:w="{W}"><w:p><w:r><w:t xml:space="preserve">Prepared for </w:t></w:r>{placeholder()}</w:p></w:ftr>'''),
    'word/footer2.xml': xml(f'''<w:ftr xmlns:w="{W}"><w:p><w:r><w:t xml:space="preserve">First page — </w:t></w:r>{placeholder()}</w:p></w:ftr>'''),
    'word/media/logo.png': logo(),
}

output = Path(__file__).with_name('minutes-template.docx')
with ZipFile(output, 'w') as archive:
    for name, content in parts.items():
        info = ZipInfo(name, (1980, 1, 1, 0, 0, 0))
        info.compress_type = ZIP_DEFLATED
        info.external_attr = 0o644 << 16
        archive.writestr(info, content)
