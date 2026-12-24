"""Roda todas as conversões pelo programa real, sem janela. Uso: python testar.py [conversor.exe]
Copia testes/entrada para testes/saida, converte, confere o conteúdo e se os originais ficaram intactos.
Antes, uma vez: python criar_etapa2.py"""
import hashlib, json, re, shutil, struct, subprocess, sys, zipfile, zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8")
AQUI = Path(__file__).parent
EXE = Path(sys.argv[1]) if len(sys.argv) > 1 else AQUI.parent / "src-tauri/target/debug/conversor.exe"
SAIDA = AQUI / "saida"
if SAIDA.exists():
    shutil.rmtree(SAIDA)
MD, PANDOC, CAB = "relatório de março.md", "relatório pandoc.docx", "avaliação com cabeçalho.docx"
PAGINA, ILUS, PE = "página de março.html", "ilustração 1.png", "foto em pé.jpg"
RECUSAR = {"escaneado.pdf", "com senha.pdf", "corrompido.pdf", "corrompido.docx", "vazio.md", "só script.html", "com senha.xlsx", "corrompida.xlsx", "vazio.csv", "falsa.jpg"}


def rodar(grupo, saida, arquivos):
    pasta = SAIDA / grupo
    shutil.copytree(AQUI / "entrada", pasta)
    rel = pasta / "_relatorio.json"
    subprocess.run([EXE, "--converter", saida, rel, *[str(pasta / a) if isinstance(a, str) else str(a) for a in arquivos]], timeout=100, check=True)
    return json.loads(rel.read_text(encoding="utf-8"))


def rodada(tarefas):
    with ThreadPoolExecutor(5) as e:
        f = {k: e.submit(rodar, k, *v) for k, v in tarefas.items()}
        return {k: x.result() for k, x in f.items()}


def ler_png(p):
    """Leitor de PNG próprio, para não conferir o programa com ele mesmo."""
    b, i, dados, tem_icc = p.read_bytes(), 8, b"", False
    while i < len(b):
        n, t = struct.unpack(">I4s", b[i:i + 8])
        c = b[i + 8:i + 8 + n]
        if t == b"IHDR":
            l, a, bits, tipo = struct.unpack(">IIBB", c[:10])
        dados += c if t == b"IDAT" else b""
        tem_icc |= t == b"iCCP"
        i += 12 + n
    assert bits == 8, bits
    k = {0: 1, 2: 3, 4: 2, 6: 4}[tipo]
    r, ant, saida = zlib.decompress(dados), bytearray(l * k), []
    for y in range(a):
        f, lin = r[y * (l * k + 1)], bytearray(r[y * (l * k + 1) + 1:(y + 1) * (l * k + 1)])
        if f:
            for x in range(l * k):
                e, c, d = lin[x - k] if x >= k else 0, ant[x], ant[x - k] if x >= k else 0
                if f == 4:
                    q = e + c - d
                    pe, pc, pd = abs(q - e), abs(q - c), abs(q - d)
                    s = e if pe <= pc and pe <= pd else c if pc <= pd else d
                else:
                    s = (e, c, (e + c) // 2)[f - 1]
                lin[x] = (lin[x] + s) & 255
        saida.append(lin)
        ant = lin
    return l, a, k, saida


falhas = 0


def conferir(nome, certo, detalhe=""):
    global falhas
    falhas += not certo
    print(f"       {'confere' if certo else 'FALHA'}: {nome} {detalhe if not certo else ''}")


antes = {p.relative_to(AQUI / "entrada"): hashlib.md5(p.read_bytes()).hexdigest() for p in (AQUI / "entrada").rglob("*") if p.is_file()}
r = rodada({
    "md-pdf": ("pdf", [MD, "antigo ansi.md", "html embutido.md", "vazio.md"]),
    "md-docx": ("docx", [MD, "antigo ansi.md", "html embutido.md"]),
    "docx-md": ("md", [PANDOC, CAB, "corrompido.docx"]),
    "docx-pdf": ("pdf", [PANDOC, CAB, "corrompido.docx"]),
    "html-pdf": ("pdf", [PAGINA, "antiga.htm", "só script.html"]),
    "html-md": ("md", [PAGINA, "antiga.htm", "só script.html"]),
    "xlsx-csv": ("csv", ["planilha de março.xlsx", "uma aba.xlsx", "com senha.xlsx", "corrompida.xlsx"]),
    "csv-xlsx": ("xlsx", ["clientes.csv", "medições.csv", "tabulado.csv", "vazio.csv"]),
    "png-jpg": ("jpg", [ILUS]),
    "jpg-png": ("png", [PE, "praia.jfif", "falsa.jpg"]),
    "img-webp": ("webp", [ILUS, PE]),
    "img-pdf": ("pdf", [ILUS, PE, "praia.jfif", "falsa.jpg"]),
    "juntar": ("juntar", [ILUS, "falsa.jpg", PE, "praia.jfif"]),
})
saiu = lambda k, i=0: Path(r[k][i]["arquivo"])
# usa resultados da primeira rodada
pdfs = [Path(x["arquivo"]) for k in ("md-pdf", "docx-pdf", "html-pdf") for x in r[k] if x["ok"]]
webps = [saiu("img-webp"), saiu("img-webp", 1)]


def animado(p):
    """Dois quadros iguais ao WebP sem perda da ilustração."""
    b = webps[0].read_bytes()
    i = 12
    while b[i:i + 4] != b"VP8L":
        i += 8 + struct.unpack("<I", b[i + 4:i + 8])[0] + (struct.unpack("<I", b[i + 4:i + 8])[0] & 1)
    corpo = b[i:]
    v = struct.unpack("<I", corpo[9:13])[0]
    l, alt = v & 0x3FFF, v >> 14 & 0x3FFF
    dim = struct.pack("<I", l)[:3] + struct.pack("<I", alt)[:3]
    f = b"\0" * 6 + dim + b"\x64\0\0" + b"\0" + corpo
    f = b"ANMF" + struct.pack("<I", len(f)) + f
    c = b"WEBP" + b"VP8X" + struct.pack("<I", 10) + b"\x12\0\0\0" + dim + b"ANIM" + struct.pack("<I", 6) + b"\0" * 6 + f * 2
    p.write_bytes(b"RIFF" + struct.pack("<I", len(c)) + c)
    return p


webps.append(animado(SAIDA / "animação.webp"))
r |= rodada({
    "pdf-md": ("md", pdfs + ["escaneado.pdf", "misto.pdf", "com senha.pdf", "corrompido.pdf"]),
    "pdf-docx": ("docx", pdfs + ["escaneado.pdf", "misto.pdf", "com senha.pdf", "corrompido.pdf"]),
    "pdf-jpg": ("jpg", ["escaneado.pdf", saiu("juntar"), "com senha.pdf", "corrompido.pdf"]),
    "pdf-png": ("png", [saiu("md-pdf"), saiu("juntar")]),
    "webp-png": ("png", webps),
    "webp-jpg": ("jpg", webps),
    "webp-pdf": ("pdf", webps),
    "csv-de-volta": ("csv", [saiu("csv-xlsx"), saiu("csv-xlsx", 1), saiu("csv-xlsx", 2)]),
})

for k, v in r.items():
    print(f"\n== {k}")
    for x in v:
        nome = Path(x["entrada"]).name
        certo = x["ok"] == (nome not in RECUSAR or (nome == "escaneado.pdf" and k == "pdf-jpg"))
        falhas += not certo
        print(f"{'ok   ' if certo else 'FALHA'} {nome} ({x['ms']} ms) -> {Path(x['arquivo']).name if x['ok'] else 'recusado: ' + x['erro']}")
        for a in x.get("avisos", []):
            print("       aviso:", a)
        if x["ok"] and x["arquivo"].endswith(".docx"):
            z = zipfile.ZipFile(x["arquivo"])
            assert z.testzip() is None
            d = z.read("word/document.xml").decode()
            n = lambda p: len(re.findall(p, d))
            print(f"       títulos {n('w:val=.Heading')}, itens {n('<w:numPr>')}, tabelas {n('<w:tbl>')}, imagens {n('<w:drawing>')}, links {n('<w:hyperlink')}")

print("\n== conteúdo")
abas = saiu("xlsx-csv")
nomes = sorted(p.name for p in abas.iterdir())
conferir("abas em arquivos separados", nomes == ["Situação _2026_.csv", "Vendas março.csv"], nomes)
csv = (abas / "Vendas março.csv").read_bytes().decode("utf-8-sig")
certo = ('Descrição;Preço;Data;Criado em;Duração;Pago;Total;CEP\r\n"Café; ""especial""";1234,5;31/03/2026;31/03/2026 10:30:00;25:30:00;VERDADEIRO;2469;01310-100\r\n'
         'Pão de queijo;0,3;01/01/2025;;;FALSO;#DIV/0!;00123\r\n;;;;;;;\r\n"Linha um\nLinha dois";0,15;;;;;-7;\r\n')
conferir("planilha para CSV, célula por célula", csv == certo, repr(csv))
t = saiu("csv-de-volta").read_bytes().decode("utf-8-sig")
certo = ('Nome;CEP;CPF;Saldo;Nascimento;Observação;Código\r\nJosé da Conceição;01310100;529.982.247-25;1234,56;05/03/1980;"Mora na rua ""A""; casa 2";1E5\r\n'
         'Ângela Müller;20040002;111.444.777-35;-89,9;17/12/1992;=1+1;12\r\nJoão;00000001;;0;;"Duas\nlinhas";0012\r\n')
conferir("CSV para Excel e de volta (clientes)", t == certo, repr(t))
t = saiu("csv-de-volta", 1).read_bytes().decode("utf-8-sig")
conferir("CSV com vírgula e ponto decimal", t == "data;sensor;valor;serial\r\n01/03/2026;Ação 1;1234,5;12345678901234567890\r\n02/03/2026;Ação 2;-0,25;98765432109876543210\r\n", repr(t))
folha = zipfile.ZipFile(saiu("csv-xlsx")).read("xl/worksheets/sheet1.xml").decode()
textos = zipfile.ZipFile(saiu("csv-xlsx")).read("xl/sharedStrings.xml").decode()
conferir("CSV não vira fórmula; saldo é número", "<f>" not in folha and "x000D" not in textos and "<v>1234.56</v>" in folha)

md = saiu("html-md").read_text(encoding="utf-8")
esperados = ["# Avaliação da estação", "**negrito**", "*itálico*", "~~riscado~~", "[link externo](https://www.gov.br/)", "- Primeiro", "  - Dentro", "3. Três", "Quadro de medições",
             "| Mês | Valores |", "a\\|b", "](página_arquivos/gráfico%201.png)", "_imagens/imagem-1.png)", "https://exemplo.invalid/foto.png", "```python\ndef soma(a, b):\n    return a + b", "> Citação", "não usa JavaScript", "url(não mexer.png)"]
faltam = [e for e in esperados if e not in re.sub(r" {2,}\|", " |", md) and e not in md]
conferir("HTML para Markdown", not faltam and "ERRO" not in md and "exemplo.invalid/x.png" not in md, f"faltam {faltam}\n{md}")
conferir("codificação antiga", "Informação antiga" in saiu("html-md", 1).read_text(encoding="utf-8") and "Não é" in saiu("html-md", 1).read_text(encoding="utf-8"))
md = Path(next(x["arquivo"] for x in r["pdf-md"] if Path(x["entrada"]).name == "página de março.pdf")).read_text(encoding="utf-8")
conferir("texto do HTML dentro do PDF", all(e in md for e in ["Avaliação da estação", "Quadro de medições", "url(não mexer.png)", "não usa JavaScript"]) and "ERRO" not in md and "Menu que" not in md, md)

l, a, k, ilus = ler_png(AQUI / "entrada" / ILUS)
l2, a2, k2, volta = ler_png(saiu("webp-png"))
iguais = all(ilus[y][x * 4 + 3] == 0 or ilus[y][x * 4:x * 4 + 4] == volta[y][x * 4:x * 4 + 4] for y in range(a) for x in range(l)) if (l, a, k) == (l2, a2, k2) == (l, a, 4) else False
conferir("PNG para WebP e de volta: pontos idênticos, com transparência", iguais, (l, a, k, l2, a2, k2))
l1, a1, _, deitada = ler_png(saiu("jpg-png", 1))
l2, a2, _, pe = ler_png(saiu("jpg-png"))
girada = (l2, a2) == (a1, l1) and all(pe[y][(l2 - 1 - x) * 3:(l2 - x) * 3] == deitada[x][y * 3:y * 3 + 3] for y in range(0, a2, 7) for x in range(0, l2, 7))
conferir("foto em pé sai em pé", girada, (l1, a1, l2, a2))
conferir("imagem com defeito fica fora do PDF e as outras entram", [f[0] for f in r["juntar"][0]["falhas"]] == [1] and saiu("juntar").name == "ilustração 1 e mais 2.pdf", r["juntar"][0])
pg = sorted(p.name for p in saiu("pdf-png", 1).iterdir())
conferir("uma imagem por página, em ordem", pg == [f"ilustração 1 e mais 2-0{i}.png" for i in (1, 2, 3)], pg)

intactos = all(hashlib.md5((SAIDA / g / n).read_bytes()).hexdigest() == h for g in r for n, h in antes.items())
print("\nOriginais intactos:", intactos, "| Falhas:", falhas)
sys.exit(1 if falhas or not intactos else 0)
