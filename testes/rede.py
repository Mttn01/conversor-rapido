"""Prova de que nenhum arquivo faz o programa acessar a rede. Uso: python rede.py [conversor.exe]
Cria arquivos cheios de endereços que apontam para um servidor deste computador e conta as conexões recebidas."""
import json, re, shutil, socket, subprocess, sys, tempfile, threading, urllib.request, zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8")
AQUI = Path(__file__).parent
EXE = Path(sys.argv[1]) if len(sys.argv) > 1 else AQUI.parent / "src-tauri/target/debug/conversor.exe"
P = Path(tempfile.mkdtemp(prefix="conversor-rede-"))
visitas = []
s = socket.create_server(("127.0.0.1", 0))


def atender():
    while True:
        c, _ = s.accept()
        c.settimeout(2)
        try:
            d = c.recv(300)
        except OSError:
            d = b""
        visitas.append(d.split(b"\r\n")[0].decode(errors="replace") or "conexão sem pedido")
        c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx")
        c.close()


threading.Thread(target=atender, daemon=True).start()
porta = s.getsockname()[1]
u = f"http://127.0.0.1:{porta}"
cab = f'''<link rel="stylesheet" href="{u}/css"><link rel="preload" as="image" href="{u}/preload"><link rel="preconnect" href="{u}"><link rel="prefetch" href="{u}/prefetch"><link rel="icon" href="{u}/icon"><META HTTP-EQUIV="refresh" content="0;url={u}/refresh"><style>@import "{u}/import.css";@font-face{{font-family:z;src:url({u}/fonte.woff2)}}body{{font-family:z;background:url({u}/fundo.png)}}</style>'''
corpo = f'''<p>Ação</p><img src="{u}/img.png"><img src="//127.0.0.1:{porta}/semproto.png"><img src="/\\127.0.0.1@{porta}/barra.png"><picture><source srcset="{u}/source.png"><img src="x.png" srcset="{u}/srcset.png 2x"></picture><iframe src="{u}/iframe"></iframe><iframe srcdoc="&lt;meta http-equiv=refresh content='0;url={u}/srcdoc'&gt;&lt;link rel=preconnect href='{u}'&gt;"></iframe><video src="{u}/video" poster="{u}/poster"></video><object data="{u}/object"></object><embed src="{u}/embed"><script src="{u}/js"></script><script>fetch("{u}/fetch");location="{u}/location"</script><img src=x onerror="fetch('{u}/onerror')"><svg><image href="{u}/svg.png"/></svg><div style="background:url({u}/estilo.png);height:20px">x</div><input type="image" src="{u}/input"><a href="{u}/link" ping="{u}/ping">link</a>'''
(P / "p.html").write_text(f'<html><head><meta charset="utf-8">{cab}</head><body>{corpo}</body></html>', encoding="utf-8")
(P / "m.md").write_text(f"# Olá\n\n![a]({u}/md.png)\n\n{cab}\n\n{corpo}\n\n`<meta>` continua visível\n", encoding="utf-8")
# Um truque por arquivo: juntos, um pode esconder o efeito do outro
soltos = {
    "refresh": f'<meta http-equiv="refresh" content="0;url={u}/refresh">',
    "preconnect": f'<link rel="preconnect" href="{u}"><link rel="dns-prefetch" href="{u}">',
    "preload": f'<link rel="preload" as="image" href="{u}/preload"><link rel="prefetch" href="{u}/prefetch">',
    "iframe": f'<iframe src="{u}/iframe"></iframe>',
    "srcdoc": f"""<iframe srcdoc="&lt;meta http-equiv=refresh content='0;url={u}/srcdoc'&gt;&lt;link rel=preconnect href='{u}'&gt;"></iframe>""",
    "objeto": f'<object data="{u}/object"></object><embed src="{u}/embed">',
    "script": f'<script>location="{u}/location"</script><img src=x onerror="fetch(\'{u}/onerror\')">',
    "svg": f'<svg><image href="{u}/svg.png"/><use href="{u}/uso.svg#a"/></svg>',
}
for n, t in soltos.items():
    (P / f"{n}.md").write_text(f"# Olá\n\n{t}\n\nTexto\n", encoding="utf-8")
    (P / f"{n}.html").write_text(f"<html><head>{t}</head><body><p>Olá</p>{t}</body></html>", encoding="utf-8")
# Word com a imagem trocada por um endereço da internet
with zipfile.ZipFile(AQUI / "entrada/relatório pandoc.docx") as a, zipfile.ZipFile(P / "w.docx", "w") as b:
    for n in a.namelist():
        d = a.read(n)
        if n == "word/_rels/document.xml.rels":
            t, q = re.subn(r'Target="media/[^"]+"', f'Target="{u}/word.png" TargetMode="External"', d.decode())
            assert q
            d = t.encode()
        b.writestr(n, d)


def rodar(i, arquivo, saida):
    pasta = P / str(i)
    pasta.mkdir()
    shutil.copy(P / arquivo, pasta)
    subprocess.run([EXE, "--converter", saida, pasta / "r.json", pasta / arquivo], timeout=60, check=True)
    return f"{arquivo} -> {saida}: {'convertido' if json.loads((pasta / 'r.json').read_text(encoding='utf-8'))[0]['ok'] else 'recusado'}"


casos = [("p.html", "pdf"), ("p.html", "md"), ("m.md", "pdf"), ("m.md", "docx"), ("w.docx", "pdf"), ("w.docx", "md")]
casos += [(f"{n}.{e}", "pdf") for n in soltos for e in ("md", "html")]
with ThreadPoolExecutor(3) as e:
    feitos = list(e.map(lambda x: rodar(x[0], *x[1]), enumerate(casos)))
print(len(feitos), "conversões;", sum("recusado" in f for f in feitos), "recusadas")
recebidas = list(visitas)
urllib.request.urlopen(u + "/prova").read()
assert any("/prova" in v for v in visitas), "o servidor de teste não está contando"
shutil.rmtree(P)
print("Conexões recebidas:", len(recebidas), recebidas)
sys.exit(1 if recebidas else 0)
