// Página oculta que lê .docx e HTML. Só transforma bytes em HTML limpo; nunca aparece para o usuário.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import JSZip from "jszip";
import { renderAsync } from "docx-preview";
// @ts-expect-error: versão para navegador, sem tipos próprios
import mammothNavegador from "mammoth/mammoth.browser.js";
import type * as Mammoth from "mammoth";

const mammoth = mammothNavegador as typeof Mammoth;

interface Tarefa { id: number; tipo: "estrutura" | "visual" | "html" | "pagina" }
interface Resultado { html: string; cabecalho: string; rodape: string; avisos: string[] }

const PAGINA = "\uE001";
const PAGINAS = "\uE002";

const ESTILOS = [
  "p[style-name='Title'] => h1:fresh",
  "p[style-name='Subtitle'] => h2:fresh",
  ...[1, 2, 3, 4, 5, 6].map((n) => `p[style-name='Título ${n}'] => h${n}:fresh`),
  "p[style-name='Quote'] => blockquote > p:fresh",
  "p[style-name='Intense Quote'] => blockquote > p:fresh",
  "p[style-name='Block Text'] => blockquote > p:fresh",
  "p[style-name='Source Code'] => pre:separator('\\n')",
  "r[style-name='Verbatim Char'] => code",
  "r[style-name='HTML Code'] => code",
  "r[style-name='Código Texto'] => code",
  "p[style-name='Código'] => pre:separator('\\n')",
  "p[style-name='HTML Preformatted'] => pre:separator('\\n')",
  "strike => del",
];

async function estrutura(dados: ArrayBuffer): Promise<Resultado> {
  const r = await mammoth.convertToHtml({ arrayBuffer: dados }, { styleMap: ESTILOS });
  const doc = new DOMParser().parseFromString(r.value, "text/html");
  arrumarParaMarkdown(doc);
  return { html: doc.body.innerHTML, cabecalho: "", rodape: "", avisos: [] };
}

/** Abre a página sem executar nada: o DOMParser não roda scripts nem baixa arquivos. */
function abrirPagina(dados: ArrayBuffer) {
  const doc = new DOMParser().parseFromString(new TextDecoder().decode(dados), "text/html");
  const avisos: string[] = [];
  if (doc.querySelector('script:not([type*="json"])')) {
    avisos.push("Esta página usa JavaScript, que não é executado. Partes criadas por ele podem faltar.");
  }
  if (doc.querySelector("iframe,object,embed,video,audio,canvas")) {
    avisos.push("Vídeos, sons e conteúdos de outras páginas ficaram de fora.");
  }
  doc.querySelectorAll("script,template,base,meta[http-equiv],iframe,object,embed,video,audio,canvas,picture > source,head noscript").forEach((e) => e.remove());
  doc.querySelectorAll("noscript").forEach((e) => e.replaceWith(...e.childNodes));
  const comentarios = doc.createTreeWalker(doc, NodeFilter.SHOW_COMMENT);
  const fora: Node[] = [];
  while (comentarios.nextNode()) fora.push(comentarios.currentNode);
  fora.forEach((c) => c.parentNode?.removeChild(c));
  for (const i of doc.querySelectorAll("img")) {
    const real = i.getAttribute("data-src");
    if (real && (!i.getAttribute("src") || i.getAttribute("src")!.startsWith("data:"))) i.setAttribute("src", real);
    ["srcset", "sizes", "loading", "data-src", "data-srcset"].forEach((a) => i.removeAttribute(a));
  }
  return { doc, avisos };
}

function htmlParaTexto(dados: ArrayBuffer): Resultado {
  const { doc, avisos } = abrirPagina(dados);
  doc.querySelectorAll("style,link,[hidden],svg").forEach((e) => e.remove());
  for (const [alvo, atributo] of [["img[src]", "src"], ["a[href]", "href"]]) {
    for (const e of doc.querySelectorAll(alvo)) e.setAttribute(atributo, e.getAttribute(atributo)!.trim().replace(/ /g, "%20"));
  }
  arrumarParaMarkdown(doc);
  return { html: doc.body.innerHTML, cabecalho: "", rodape: "", avisos };
}

/** Prepara a página para impressão. As marcas \uE010 e \uE012 são trocadas por arquivos locais em html.rs. */
function pagina(dados: ArrayBuffer): Resultado {
  const { doc, avisos } = abrirPagina(dados);
  const visivel = doc.body.cloneNode(true) as HTMLElement;
  visivel.querySelectorAll("style,link").forEach((e) => e.remove());
  if (!visivel.textContent?.trim() && !visivel.querySelector("img,svg")) return { html: "", cabecalho: "", rodape: "", avisos };
  const marcar = (css: string) =>
    css.replace(/url\(\s*(?:"([^"]*)"|'([^']*)'|([^)"']*))\s*\)/gi, (t, a, b, c) => {
      const u = (a ?? b ?? c).trim();
      return !u || /^(data:|#)/i.test(u) ? t : `url('\uE010${u}\uE011')`;
    });
  for (const s of doc.querySelectorAll("style")) {
    // @import dentro da página é tratado como um arquivo de estilo à parte.
    const imports: string[] = [];
    const css = (s.textContent ?? "").replace(/@import\s+(?:url\(\s*)?["']?([^"')\s;]+)["']?\s*\)?[^;]*;/gi, (_, u) => (imports.push(`\uE012${u}\uE013`), ""));
    s.textContent = imports.join("") + marcar(css);
  }
  for (const e of doc.querySelectorAll("[style*='url(' i]")) e.setAttribute("style", marcar(e.getAttribute("style")!));
  for (const l of doc.querySelectorAll("link")) {
    const href = l.getAttribute("href")?.trim();
    if (!href || !/\bstylesheet\b/i.test(l.rel) || /\balternate\b/i.test(l.rel)) { l.remove(); continue; }
    const s = doc.createElement("style");
    if (l.media) s.media = l.media;
    s.textContent = `\uE012${href}\uE013`;
    l.replaceWith(s);
  }
  for (const a of doc.querySelectorAll("a[href]")) {
    if (!/^\s*(#|https?:|mailto:|tel:)/i.test(a.getAttribute("href")!)) a.removeAttribute("href");
  }
  // Vem antes dos estilos da página, que continuam mandando quando dizem outra coisa.
  const base = doc.createElement("style");
  base.textContent = "@page{size:A4;margin:15mm}img{max-width:100%}tr,img{break-inside:avoid}";
  const charset = doc.createElement("meta");
  charset.setAttribute("charset", "utf-8");
  doc.querySelectorAll("meta[charset]").forEach((m) => m.remove());
  doc.head.prepend(charset, base);
  const tipo = doc.compatMode === "CSS1Compat" ? "<!doctype html>" : "";
  return { html: tipo + doc.documentElement.outerHTML, cabecalho: "", rodape: "", avisos };
}

/** Markdown exige cabeçalho em toda tabela e uma linha só por célula. */
function arrumarParaMarkdown(doc: Document) {
  // Notas de rodapé: marcas trocadas por [^1] em conversao.rs
  for (const a of doc.querySelectorAll<HTMLAnchorElement>('sup > a[href^="#footnote-"], sup > a[href^="#endnote-"]')) {
    a.parentElement!.replaceWith(`\uE003${a.textContent!.replace(/\D/g, "")}\uE004`);
  }
  for (const li of doc.querySelectorAll<HTMLElement>('ol > li[id^="footnote-"], ol > li[id^="endnote-"]')) {
    li.querySelectorAll('a[href^="#footnote-ref"], a[href^="#endnote-ref"]').forEach((a) => a.remove());
    const p = doc.createElement("p");
    p.textContent = `\uE003${[...li.parentElement!.children].indexOf(li) + 1}\uE004: ${li.textContent!.trim()}`;
    doc.body.append(p);
  }
  doc.querySelectorAll('ol:has(> li[id^="footnote-"]), ol:has(> li[id^="endnote-"])').forEach((o) => o.remove());
  for (const c of doc.querySelectorAll<HTMLInputElement>("input[type=checkbox]")) {
    c.replaceWith(c.hasAttribute("checked") ? "\uE005" : "\uE006");
  }
  for (const a of doc.querySelectorAll("a[id]:not([href])")) a.replaceWith(...a.childNodes);
  for (const a of doc.querySelectorAll("code a")) a.replaceWith(...a.childNodes); // código não aceita link
  for (const h of doc.querySelectorAll("h1,h2,h3,h4,h5,h6")) {
    for (const s of h.querySelectorAll("strong")) s.replaceWith(...s.childNodes);
  }
  for (const pre of doc.querySelectorAll("pre")) {
    const code = doc.createElement("code");
    const lingua = [pre, pre.querySelector("code")].map((e) => e?.className.match(/\blang(?:uage)?-[\w+#-]+/)?.[0]).find(Boolean);
    if (lingua) code.className = lingua.replace(/^lang-/, "language-");
    pre.querySelectorAll("br").forEach((b) => b.replaceWith("\n"));
    code.textContent = pre.textContent;
    pre.replaceChildren(code);
  }
  for (const cel of doc.querySelectorAll("td,th")) {
    for (const p of [...cel.querySelectorAll("p,li,div")]) {
      if (p.nextElementSibling || p.parentElement?.nextElementSibling) p.append(doc.createElement("br"));
    }
    for (const p of [...cel.querySelectorAll("p,ul,ol,li,div")]) p.replaceWith(...p.childNodes);
  }
  for (const t of doc.querySelectorAll("table")) {
    const legenda = t.querySelector(":scope > caption");
    if (legenda) {
      const p = doc.createElement("p");
      p.append(...legenda.childNodes);
      t.before(p);
    }
    // Células mescladas viram células vazias, para as colunas continuarem alinhadas.
    const linhas = [...t.querySelectorAll("tr")].filter((l) => l.closest("table") === t);
    linhas.forEach((l, i) => {
      for (const c of [...l.children] as HTMLTableCellElement[]) {
        const [cs, rs] = [c.colSpan, c.rowSpan];
        const col = [...l.children].indexOf(c);
        for (let k = 1; k < cs; k++) c.after(doc.createElement("td"));
        for (let k = 1; k < rs && linhas[i + k]; k++) {
          for (let j = 0; j < cs; j++) {
            linhas[i + k].insertBefore(doc.createElement("td"), linhas[i + k].children[col] ?? null);
          }
        }
        c.removeAttribute("colspan");
        c.removeAttribute("rowspan");
      }
    });
    if (!linhas.length) continue;
    const thead = doc.createElement("thead");
    const tbody = doc.createElement("tbody");
    for (const c of [...linhas[0].children]) {
      const th = doc.createElement("th");
      th.append(...c.childNodes);
      for (const s of th.querySelectorAll("strong")) s.replaceWith(...s.childNodes);
      c.replaceWith(th);
    }
    thead.append(linhas[0]);
    tbody.append(...linhas.slice(1));
    t.replaceChildren(thead, tbody);
  }
}

async function visual(dados: ArrayBuffer): Promise<Resultado> {
  const corpo = document.createElement("div");
  const estilos = document.createElement("div");
  document.body.replaceChildren(estilos, corpo);
  await renderAsync(await marcarNumeros(dados), corpo, estilos, {
    inWrapper: false, breakPages: true, ignoreLastRenderedPageBreak: true, useBase64URL: true, className: "docx",
  });
  await Promise.race([document.fonts.ready, new Promise((r) => setTimeout(r, 3000))]);
  const secoes = [...corpo.querySelectorAll<HTMLElement>("section.docx")];
  const paginas: string[] = [];
  const medidas = secoes.map((s, i) => {
    const e = s.style;
    // Como no Word, cabeçalho alto empurra o texto para baixo.
    const folga = (tipo: "header" | "footer", lado: "marginTop" | "marginBottom", margem: string) => {
      const h = s.querySelector<HTMLElement>(`:scope > ${tipo}`);
      if (!h) return margem;
      const distancia = h.style[lado].match(/calc\(([\d.]+pt)/)?.[1] ?? "35pt";
      h.style.minHeight = "0";
      // Inclui o que está posicionado para fora da caixa do cabeçalho.
      const r = h.getBoundingClientRect();
      const partes = [h, ...h.querySelectorAll("*")].map((x) => x.getBoundingClientRect()).filter((x) => x.height > 0);
      const altura = tipo === "header"
        ? Math.max(...partes.map((x) => x.bottom), r.top) - r.top
        : r.bottom - Math.min(...partes.map((x) => x.top), r.bottom);
      return `max(${margem || "2cm"}, calc(${distancia} + ${Math.ceil(altura) + 6}px))`;
    };
    const m = {
      tamanho: e.width && e.minHeight ? `${e.width} ${e.minHeight}` : "A4",
      topo: folga("header", "marginTop", e.paddingTop || "2cm"),
      base: folga("footer", "marginBottom", e.paddingBottom || "2cm"),
      esq: e.paddingLeft || "2cm", dir: e.paddingRight || "2cm",
    };
    paginas.push(`@page p${i}{size:${m.tamanho};margin:${m.topo} ${m.dir} ${m.base} ${m.esq}}`);
    return m;
  });
  const pegar = (tipo: string) =>
    [secoes[1], secoes[0], ...secoes.slice(2)].map((s) => s?.querySelector<HTMLElement>(`:scope > ${tipo}`)).find(Boolean) ?? null;
  const m = medidas[0];
  const cabecalho = moldura(pegar("header"), m, "topo");
  const rodape = moldura(pegar("footer"), m, "base");
  secoes.forEach((s, i) => {
    s.querySelectorAll(":scope > header, :scope > footer").forEach((x) => x.remove());
    for (const p of ["width", "min-height", "padding-top", "padding-bottom", "padding-left", "padding-right"]) {
      s.style.removeProperty(p);
    }
    s.style.setProperty("page", `p${i}`);
  });
  const css = [...estilos.querySelectorAll("style")].map((s) => s.textContent).join("\n");
  const html =
    `<style>${css}</style><style>${paginas.join("")}
    ${["Aptos", "Aptos Display", "Aptos Narrow"].map((f) => `@font-face{font-family:"${f}";src:local("${f}"),local("Calibri")}` +
      [["Bold", "700", "normal"], ["Italic", "400", "italic"], ["Bold Italic", "700", "italic"]].map(([n, p, e]) =>
        `@font-face{font-family:"${f}";font-weight:${p};font-style:${e};src:local("${f} ${n}"),local("Calibri ${n}")}`).join("")).join("")}
    html,body{margin:0;font-family:Calibri,"Segoe UI",sans-serif}
    section.docx{display:block!important;box-shadow:none!important;margin:0!important;padding:0!important;overflow:visible!important}
    section.docx+section.docx{break-before:page}
    tr,img{break-inside:avoid}</style>` + corpo.innerHTML;
  document.body.replaceChildren();
  return { html, cabecalho, rodape, avisos: [] };
}

/** Troca o resultado gravado dos campos PAGE e NUMPAGES por marcas, para numerar na impressão. */
async function marcarNumeros(dados: ArrayBuffer): Promise<Blob> {
  const zip = await JSZip.loadAsync(dados);
  const marca = (instr: string) => {
    const c = instr.trim().split(/\s+/)[0]?.toUpperCase();
    return c === "PAGE" ? PAGINA : c === "NUMPAGES" ? PAGINAS : null;
  };
  for (const nome of Object.keys(zip.files).filter((n) => /^word\/(header|footer)\d*\.xml$/.test(n))) {
    const xml = new DOMParser().parseFromString(await zip.files[nome].async("string"), "application/xml");
    for (const f of xml.getElementsByTagName("w:fldSimple")) {
      const m = marca(f.getAttribute("w:instr") ?? "");
      const t = f.getElementsByTagName("w:t")[0];
      if (m && t) t.textContent = m;
    }
    let instr = "";
    let fase = 0; // 0 fora, 1 instrução, 2 resultado, 3 resultado já marcado
    for (const e of xml.getElementsByTagName("*")) {
      if (e.nodeName === "w:fldChar") {
        const tipo = e.getAttribute("w:fldCharType");
        fase = tipo === "begin" ? 1 : tipo === "separate" ? 2 : 0;
        if (tipo === "begin") instr = "";
      } else if (e.nodeName === "w:instrText" && fase === 1) instr += e.textContent;
      else if (e.nodeName === "w:t" && fase >= 2 && marca(instr)) {
        e.textContent = fase === 2 ? marca(instr) : "";
        fase = 3;
      }
    }
    zip.file(nome, new XMLSerializer().serializeToString(xml));
  }
  return zip.generateAsync({ type: "blob" });
}

const COPIAR = [
  "font-family", "font-size", "font-weight", "font-style", "color", "text-align", "text-decoration-line",
  "text-transform", "display", "margin", "padding", "border-top", "border-bottom", "border-collapse",
  "background-color", "vertical-align", "white-space", "width", "height", "line-height",
];

/** Cabeçalho e rodapé saem em um documento à parte, então cada estilo vai junto do elemento. */
function moldura(el: HTMLElement | null, m: { topo: string; base: string; esq: string; dir: string }, lado: "topo" | "base"): string {
  if (!el || !(el.textContent?.trim() || el.querySelector("img"))) return "";
  const original = [el, ...el.querySelectorAll<HTMLElement>("*")];
  const copia = el.cloneNode(true) as HTMLElement;
  [copia, ...copia.querySelectorAll<HTMLElement>("*")].forEach((c, i) => {
    const s = getComputedStyle(original[i]);
    const fixa = original[i].tagName === "IMG" || original[i].tagName === "TD";
    const css = COPIAR.filter((p) => fixa || (p !== "width" && p !== "height"))
      .map((p) => `${p}:${s.getPropertyValue(p).replace(/"/g, "'")}`).join(";");
    c.removeAttribute("class");
    c.setAttribute("style", css);
  });
  const dentro = copia.innerHTML
    .replaceAll(PAGINA, '<span class="pageNumber"></span>')
    .replaceAll(PAGINAS, '<span class="totalPages"></span>');
  const distancia = el.style[lado === "topo" ? "marginTop" : "marginBottom"].match(/calc\(([\d.]+pt)/)?.[1] ?? "35pt";
  // O molde de impressão do Edge acrescenta 15pt próprios na borda; aqui eles são descontados.
  const pos = lado === "topo"
    ? `position:relative;top:-15pt;padding-top:${distancia}`
    : `position:relative;top:15pt;padding-bottom:${distancia}`;
  return `<div style="box-sizing:border-box;width:100%;${pos};padding-left:${m.esq};padding-right:${m.dir}">${dentro}</div>`;
}

await listen<Tarefa>("motor-tarefa", async ({ payload: { id, tipo } }) => {
  let resultado: Resultado | null = null;
  let erro: string | null = null;
  try {
    const dados = await invoke<ArrayBuffer>("motor_dados", { id });
    resultado = tipo === "html" ? htmlParaTexto(dados) : tipo === "pagina" ? pagina(dados)
      : tipo === "estrutura" ? await estrutura(dados) : await visual(dados);
  } catch (e) {
    erro = String(e);
  }
  await invoke("motor_resultado", { id, resultado, erro });
});
await invoke("motor_pronto");
