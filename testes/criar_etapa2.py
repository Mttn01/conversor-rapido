"""Cria os arquivos de teste da etapa 2 em testes/entrada (planilhas, CSV, HTML e imagens)."""
import base64, struct, zipfile, zlib
from pathlib import Path
E = Path(__file__).parent / "entrada"


def xlsx(nome, abas):
    """abas: [(nome, xml das linhas)]. Escrito à mão, sem usar as bibliotecas do programa."""
    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'
    cab = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    n = range(1, len(abas) + 1)
    with zipfile.ZipFile(E / nome, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", cab + '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>' + "".join(f'<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>' for i in n) + "</Types>")
        z.writestr("_rels/.rels", cab + '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>')
        z.writestr("xl/workbook.xml", cab + f"<workbook {ns}><sheets>" + "".join(f'<sheet name="{a[0]}" sheetId="{i}" r:id="rId{i}"/>' for i, a in zip(n, abas)) + "</sheets></workbook>")
        rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
        z.writestr("xl/_rels/workbook.xml.rels", cab + '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' + "".join(f'<Relationship Id="rId{i}" Type="{rel}worksheet" Target="worksheets/sheet{i}.xml"/>' for i in n) + f'<Relationship Id="rId90" Type="{rel}styles" Target="styles.xml"/><Relationship Id="rId91" Type="{rel}sharedStrings" Target="sharedStrings.xml"/></Relationships>')
        # estilos: 0 geral, 1 data, 2 data e hora, 3 duração, 4 moeda, 5 porcentagem
        z.writestr("xl/styles.xml", cab + f'<styleSheet {ns}><numFmts count="2"><numFmt numFmtId="164" formatCode="[h]:mm:ss"/><numFmt numFmtId="165" formatCode="&quot;R$&quot;\\ #,##0.00"/></numFmts><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="6">' + "".join(f'<xf numFmtId="{f}" applyNumberFormat="1"/>' for f in (0, 14, 22, 164, 165, 9)) + "</cellXfs></styleSheet>")
        z.writestr("xl/sharedStrings.xml", cab + f'<sst {ns}><si><t>Descrição</t></si><si><t>Café; "especial"</t></si><si><r><t xml:space="preserve">Pão </t></r><r><rPr><b/></rPr><t>de queijo</t></r></si><si><t xml:space="preserve">Linha um\nLinha dois</t></si></sst>')
        for i, a in zip(n, abas):
            z.writestr(f"xl/worksheets/sheet{i}.xml", cab + f"<worksheet {ns}><sheetData>{a[1]}</sheetData></worksheet>")


t = lambda r, s: f'<c r="{r}" t="inlineStr"><is><t>{s}</t></is></c>'
v = lambda r, x, s=0: f'<c r="{r}" s="{s}"><v>{x}</v></c>'
vendas = (
    f'<row r="1"><c r="A1" t="s"><v>0</v></c>{t("B1", "Preço")}{t("C1", "Data")}{t("D1", "Criado em")}{t("E1", "Duração")}{t("F1", "Pago")}{t("G1", "Total")}{t("H1", "CEP")}</row>'
    f'<row r="2"><c r="A2" t="s"><v>1</v></c>{v("B2", "1234.5", 4)}{v("C2", 46112, 1)}{v("D2", "46112.4375", 2)}{v("E2", "1.0625", 3)}<c r="F2" t="b"><v>1</v></c><c r="G2"><f>B2*2</f><v>2469</v></c>{t("H2", "01310-100")}</row>'
    f'<row r="3"><c r="A3" t="s"><v>2</v></c>{v("B3", "0.30000000000000004")}{v("C3", 45658, 1)}<c r="F3" t="b"><v>0</v></c><c r="G3" t="e"><f>1/0</f><v>#DIV/0!</v></c>{t("H3", "00123")}</row>'
    f'<row r="5"><c r="A5" t="s"><v>3</v></c>{v("B5", "0.15", 5)}{v("G5", "-7")}</row>')
xlsx("planilha de março.xlsx", [("Vendas março", vendas), ("Vazia", ""), ("Situação &lt;2026&gt;", f'<row r="1">{t("A1", "Órgão")}{t("B1", "Situação")}</row><row r="2">{t("A2", "Prefeitura")}{t("B2", "Concluído")}</row>')])
xlsx("uma aba.xlsx", [("Plan1", f'<row r="1">{t("A1", "Água")}{t("B1", "Soma")}</row><row r="2">{v("A2", 10)}<c r="B2"><f>A2+1</f></c></row>')])
(E / "com senha.xlsx").write_bytes(bytes.fromhex("D0CF11E0A1B11AE1") + bytes(2000))
(E / "corrompida.xlsx").write_bytes(b"PK\x03\x04 isto nao e uma planilha")

(E / "clientes.csv").write_bytes((
    "Nome;CEP;CPF;Saldo;Nascimento;Observação;Código\r\n"
    'José da Conceição;01310100;529.982.247-25;1.234,56;05/03/1980;"Mora na rua ""A""; casa 2";1E5\r\n'
    "Ângela Müller;20040002;111.444.777-35;-89,90;17/12/1992;=1+1;12\r\n"
    'João;00000001;;0,00;;"Duas\r\nlinhas";0012\r\n').encode("cp1252"))
(E / "medições.csv").write_text("data,sensor,valor,serial\n2026-03-01,Ação 1,1234.5,12345678901234567890\n2026-03-02,Ação 2,-0.25,98765432109876543210\n", encoding="utf-8")
(E / "tabulado.csv").write_text("Mês\tTotal\tPeso\nmarço\t10\t1.234\nabril\t20\t5.678\n", encoding="utf-16")
(E / "vazio.csv").write_text(";;\n;;\n", encoding="utf-8")


def png(l, a, cor):
    d = b"".join(b"\0" + b"".join(bytes(cor(x, y)) for x in range(l)) for y in range(a))
    b = lambda n, c: struct.pack(">I", len(c)) + n + c + struct.pack(">I", zlib.crc32(n + c))
    return b"\x89PNG\r\n\x1a\n" + b(b"IHDR", struct.pack(">IIBBBBB", l, a, 8, 2, 0, 0, 0)) + b(b"IDAT", zlib.compress(d)) + b(b"IEND", b"")


arq = E / "página_arquivos"
(arq / "css").mkdir(parents=True, exist_ok=True)
(arq / "fundo.png").write_bytes(png(16, 16, lambda x, y: (255, 214, 102) if (x + y) % 16 < 8 else (255, 236, 179)))
(arq / "gráfico 1.png").write_bytes(png(240, 120, lambda x, y: (10, 95, 138) if 120 - y < 20 + x // 40 * 18 and x % 40 < 30 else (240, 244, 247)))
(arq / "css/base.css").write_text("@charset 'utf-8';\nh1{color:#0a5f8a;border-bottom:3px solid #0a5f8a}\ntable{border-collapse:collapse}td,th{border:1px solid #888;padding:6px 10px}", encoding="utf-8")
(arq / "estilo.css").write_text('@import url("css/base.css");\nbody{font-family:Georgia,serif}\n.destaque{background:url(fundo.png);padding:14px}\n@media print{.menu{display:none}}', encoding="utf-8")
mini = base64.b64encode(png(24, 24, lambda x, y: (165, 40, 31))).decode()
(E / "página de março.html").write_text(f"""<!doctype html><html lang="pt-BR"><head><meta charset="utf-8"><title>Relatório da página</title>
<base href="https://exemplo.invalid/"><link rel="stylesheet" href="página_arquivos/estilo.css"><link rel="stylesheet" href="https://exemplo.invalid/web.css">
<style>.nota{{font-style:italic}} .cor{{background:#1c6b3c;color:#fff;padding:4px}}</style><script>document.title="mudou"</script></head><body>
<!-- comentário com <img src="nada.png"> -->
<nav class="menu"><a href="outra.html">Menu que não é impresso</a></nav>
<h1>Avaliação da estação</h1><p class="destaque">Ação, coração, <b>negrito</b>, <i>itálico</i>, <s>riscado</s> e <a href="https://www.gov.br/">link externo</a>. Preço: R$ 10 * 2 = 20_ok.</p>
<h2>Lista</h2><ul><li>Primeiro<ul><li>Dentro</li></ul></li><li>Segundo</li></ul><ol start="3"><li>Três</li><li>Quatro</li></ol>
<h2>Tabela</h2><table><caption>Quadro de medições</caption><tr><th>Mês</th><th colspan="2">Valores</th></tr><tr><td>Março</td><td><p>1</p><p>2</p></td><td>a|b</td></tr></table>
<h2>Imagens</h2><img src="página_arquivos/gráfico%201.png" srcset="https://exemplo.invalid/x.png 2x" loading="lazy" alt="Gráfico de barras" width="240"> <img src="data:image/png;base64,{mini}" alt="Quadrado"> <img src="https://exemplo.invalid/foto.png" alt="Foto da internet">
<pre class="language-python"><code>def soma(a, b):
    return a + b  # "url(teste.png)" e &lt;img src="x"&gt;</code></pre><p class="cor">Texto claro em fundo verde: url(não mexer.png)</p>
<blockquote><p>Citação</p></blockquote><noscript><p>Texto para quem não usa JavaScript</p></noscript><script>document.body.innerHTML = "ERRO: script rodou"</script>
<iframe src="https://exemplo.invalid/"></iframe></body></html>""", encoding="utf-8")
(E / "antiga.htm").write_bytes('<html><head><meta http-equiv="Content-Type" content="text/html; charset=iso-8859-1"><title>x</title></head><body bgcolor="#ffffff"><font color="red">Informação antiga</font><p>Não é UTF-8.</body></html>'.encode("latin-1"))
(E / "só script.html").write_text('<html><body><div id="app"></div><script src="app.js"></script></body></html>', encoding="utf-8")

praia = (E / "fotos/praia.jpg").read_bytes()
exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0"
(E / "foto em pé.jpg").write_bytes(praia[:2] + b"\xff\xe1" + struct.pack(">H", len(exif) + 2) + exif + praia[2:])
(E / "ilustração 1.png").write_bytes((E / "fotos/ilustração 1.png").read_bytes())
(E / "praia.jfif").write_bytes(praia)
(E / "falsa.jpg").write_bytes(b"isto nao e uma foto" * 20)
