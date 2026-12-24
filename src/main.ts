import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";

interface Saida { id: string; rotulo: string }
interface Info { caminho: string; nome: string; tamanho: number; tipo: string; saidas: Saida[]; erro: string | null }
interface Feito { arquivo: string; nome: string; pasta: boolean; avisos: string[] }
type Estado = "espera" | "convertendo" | "pronto" | "falhou";
interface Item extends Info { id: number; escolha: string; estado: Estado; etapa: string; pct: number; feito?: Feito; li: HTMLLIElement }

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const itens: Item[] = [];
let proximo = 1;
let trabalhando = false;
let temWord = true;

// ---------- tema
const tema = $<HTMLButtonElement>("tema");
const escuroDoSistema = matchMedia("(prefers-color-scheme: dark)");
function aplicarTema() {
  const t = localStorage.getItem("tema") ?? (escuroDoSistema.matches ? "escuro" : "claro");
  document.documentElement.dataset.tema = t;
  tema.textContent = t === "escuro" ? "Tema claro" : "Tema escuro";
}
tema.onclick = () => {
  localStorage.setItem("tema", document.documentElement.dataset.tema === "escuro" ? "claro" : "escuro");
  aplicarTema();
};
escuroDoSistema.onchange = aplicarTema;
aplicarTema();

// ---------- lista
function el<K extends keyof HTMLElementTagNameMap>(tag: K, classe = "", texto = "") {
  const e = document.createElement(tag);
  if (classe) e.className = classe;
  if (texto) e.textContent = texto;
  return e;
}

function tamanho(b: number) {
  const n = (v: number) => v.toLocaleString("pt-BR", { maximumFractionDigits: 1 });
  return b < 1024 ? `${b} bytes` : b < 1048576 ? `${n(b / 1024)} KB` : `${n(b / 1048576)} MB`;
}

const ehImagem = (tipo: string) => ["jpg", "png", "webp"].includes(tipo);

/** Imagens na fila com PDF escolhido, na ordem da lista. */
const paraJuntar = () => itens.filter((i) => i.estado === "espera" && ehImagem(i.tipo) && i.escolha === "pdf");
const vaiJuntar = () => $<HTMLInputElement>("juntar").checked && paraJuntar().length > 1;

/** Arquivos na fila que podem receber a mesma escolha: do mesmo tipo, ou todas as imagens. */
function parecidos(i: Item) {
  return itens.filter((x) => x.estado === "espera" && (x.tipo === i.tipo || (ehImagem(x.tipo) && ehImagem(i.tipo))));
}

function aviso(i: Item): string {
  if (i.estado !== "espera") return "";
  if (i.tipo === "pdf" && !ehImagem(i.escolha)) return "A partir de PDF, parte da formatação pode se perder.";
  if (i.tipo === "docx" && i.escolha === "pdf" && !temWord) {
    return "Microsoft Word não encontrado: o conversor interno será usado e o visual pode mudar.";
  }
  return "";
}

function desenhar(i: Item) {
  const li = i.li;
  li.className = i.estado;
  const topo = el("div", "topo");
  topo.append(el("span", "tipo", i.tipo.toUpperCase() || "?"));
  const nome = el("div", "nome");
  const forte = el("strong", "", i.nome);
  forte.title = i.caminho;
  nome.append(forte, el("small", "", tamanho(i.tamanho)));
  topo.append(nome);

  const acoes = el("div", "acoes");
  if (i.estado === "espera") {
    const g = el("div", "formatos");
    g.setAttribute("role", "radiogroup");
    g.setAttribute("aria-label", `Converter ${i.nome} para`);
    g.append(el("span", "", "para"));
    for (const s of i.saidas) {
      const b = el("button", "", s.rotulo);
      b.type = "button";
      b.setAttribute("role", "radio");
      b.setAttribute("aria-checked", String(i.escolha === s.id));
      b.onclick = () => { i.escolha = s.id; parecidos(i).forEach(desenhar); atualizar(); };
      g.append(b);
    }
    acoes.append(g);
    const ordem = paraJuntar();
    if (vaiJuntar() && ordem.indexOf(i) > 0) {
      const b = el("button", "fechar", "↑");
      b.title = "Colocar antes no PDF";
      b.setAttribute("aria-label", `Colocar ${i.nome} antes no PDF`);
      b.onclick = () => subir(i);
      acoes.append(b);
    }
  } else if (i.estado === "pronto") {
    const varios = i.feito!.pasta;
    const abrir = el("button", "", varios ? "Abrir pasta" : "Abrir arquivo");
    abrir.onclick = () => agir("abrir", i);
    acoes.append(abrir);
    const pasta = el("button", "", "Abrir pasta");
    pasta.onclick = () => agir("mostrar_na_pasta", i);
    if (!varios) acoes.append(pasta);
  }
  if (i.estado !== "convertendo") {
    const x = el("button", "fechar", "×");
    x.setAttribute("aria-label", `Tirar ${i.nome} da lista`);
    x.onclick = () => { itens.splice(itens.indexOf(i), 1); li.remove(); parecidos(i).forEach(desenhar); atualizar(); };
    acoes.append(x);
  }
  topo.append(acoes);
  li.replaceChildren(topo);

  const nota = (t: string, c = "") => li.append(el("p", `nota ${c}`, t));
  if (i.estado === "convertendo") {
    const barra = el("progress");
    barra.max = 1;
    barra.value = i.pct;
    barra.setAttribute("aria-label", `Andamento de ${i.nome}`);
    li.append(barra);
    nota(i.etapa);
  }
  if (i.estado === "pronto" && i.feito) {
    nota(i.feito.pasta ? `Pronto: vários arquivos na pasta "${i.feito.nome}"` : `Pronto: ${i.feito.nome}`, "certo");
    i.feito.avisos.forEach((a) => nota(a));
  }
  if (i.estado === "falhou") nota(i.etapa, "erro");
  if (aviso(i)) nota(aviso(i));

  const iguais = parecidos(i).filter((x) => x.saidas.some((s) => s.id === i.escolha));
  if (i.estado === "espera" && iguais.some((x) => x.escolha !== i.escolha)) {
    const s = i.saidas.find((s) => s.id === i.escolha)!;
    const b = el("button", "todos", `Usar ${s.rotulo} ${ehImagem(i.tipo) ? "nas outras imagens" : `em todos os ${i.tipo.toUpperCase()}`}`);
    b.onclick = () => { iguais.forEach((x) => (x.escolha = i.escolha)); parecidos(i).forEach(desenhar); atualizar(); };
    li.append(b);
  }
}

/** Troca de lugar com a imagem anterior do mesmo PDF. */
function subir(i: Item) {
  const ordem = paraJuntar();
  const antes = ordem[ordem.indexOf(i) - 1];
  itens.splice(itens.indexOf(i), 1);
  itens.splice(itens.indexOf(antes), 0, i);
  antes.li.before(i.li);
  ordem.forEach(desenhar);
  i.li.querySelector<HTMLButtonElement>(".fechar")?.focus();
}

async function agir(comando: string, i: Item) {
  try {
    await invoke(comando, { caminho: i.feito!.arquivo });
  } catch (e) {
    recado(String(e));
  }
}

function recado(t: string) {
  $("recado").textContent = t;
  $("recado").hidden = !t;
}

function atualizar() {
  const n = (e: Estado) => itens.filter((i) => i.estado === e).length;
  document.body.classList.toggle("com-arquivos", itens.length > 0);
  $("rodape").hidden = itens.length === 0;
  const b = $<HTMLButtonElement>("converter");
  b.disabled = trabalhando || n("espera") === 0;
  b.textContent = trabalhando ? "Convertendo…" : n("espera") > 1 ? `Converter ${n("espera")} arquivos` : "Converter";
  $<HTMLButtonElement>("limpar").disabled = trabalhando;
  const fotos = paraJuntar().length;
  $("juntar-linha").hidden = fotos < 2;
  $("juntar-texto").textContent = `Juntar as ${fotos} imagens em um só PDF, na ordem da lista`;
  const partes = [];
  if (n("pronto")) partes.push(n("pronto") === 1 ? "1 pronto" : `${n("pronto")} prontos`);
  if (n("falhou")) partes.push(n("falhou") === 1 ? "1 com problema" : `${n("falhou")} com problema`);
  $("resumo").textContent = partes.join(", ");
}

async function adicionar(caminhos: string[]) {
  const novos = caminhos.filter((c) => !itens.some((i) => i.caminho === c && i.estado === "espera"));
  if (!novos.length) return;
  recado("");
  for (const info of await invoke<Info[]>("analisar", { caminhos: novos })) {
    const i: Item = {
      ...info, id: proximo++, escolha: info.saidas[0]?.id ?? "", pct: 0,
      estado: info.erro ? "falhou" : "espera", etapa: info.erro ?? "", li: el("li"),
    };
    itens.push(i);
    $("fila").append(i.li);
  }
  itens.forEach(desenhar);
  atualizar();
}

async function converter() {
  if (trabalhando) return;
  trabalhando = true;
  // Arquivos soltos durante a conversão também entram na vez.
  for (let i; (i = itens.find((x) => x.estado === "espera")); ) {
    if (vaiJuntar() && paraJuntar().includes(i)) {
      await juntar(paraJuntar());
      continue;
    }
    i.estado = "convertendo";
    i.etapa = "Começando";
    desenhar(i);
    atualizar();
    try {
      i.feito = await invoke<Feito>("converter", { id: i.id, caminho: i.caminho, saida: i.escolha });
      i.estado = "pronto";
    } catch (e) {
      i.estado = "falhou";
      i.etapa = String(e);
    }
    desenhar(i);
  }
  trabalhando = false;
  atualizar();
}

async function juntar(grupo: Item[]) {
  grupo.forEach((i) => { i.estado = "convertendo"; i.etapa = "Aguardando a vez"; });
  grupo.forEach(desenhar);
  atualizar();
  try {
    const { feito, falhas } = await invoke<{ feito: Feito; falhas: [number, string][] }>(
      "juntar_imagens", { ids: grupo.map((i) => i.id), caminhos: grupo.map((i) => i.caminho) });
    const motivo = new Map(falhas);
    grupo.forEach((i, n) => {
      const erro = motivo.get(n);
      i.estado = erro ? "falhou" : "pronto";
      i.etapa = erro ? `${erro} Ela ficou fora do PDF.` : "";
      if (!erro) i.feito = { ...feito, avisos: n === 0 ? feito.avisos : [] };
    });
  } catch (e) {
    grupo.forEach((i) => { i.estado = "falhou"; i.etapa = String(e); });
  }
  grupo.forEach(desenhar);
}

// ---------- entrada
const soltar = $("soltar");
soltar.onclick = async () => adicionar(await invoke<string[]>("escolher_arquivos"));
$("converter").onclick = converter;
$("juntar").onchange = () => paraJuntar().forEach(desenhar);
$("limpar").onclick = () => { itens.length = 0; $("fila").replaceChildren(); recado(""); atualizar(); };

void getCurrentWebview().onDragDropEvent(({ payload: p }) => {
  document.body.classList.toggle("arrastando", p.type === "enter" || p.type === "over");
  if (p.type === "drop") void adicionar(p.paths);
});
void listen<{ id: number; pct: number; etapa: string }>("andamento", ({ payload }) => {
  const i = itens.find((x) => x.id === payload.id && x.estado === "convertendo");
  if (!i) return;
  i.pct = payload.pct;
  i.etapa = payload.etapa;
  // Só a barra e o texto mudam; redesenhar tudo tiraria o foco do teclado.
  const [barra, nota] = [i.li.querySelector("progress"), i.li.querySelector(".nota")];
  if (barra) barra.value = i.pct;
  if (nota) nota.textContent = i.etapa;
});
void invoke<{ word: boolean; aceitos: string }>("ambiente").then((a) => {
  temWord = a.word;
  $("soltar-dica").textContent = `ou clique para escolher. Aceita ${a.aceitos}.`;
  itens.forEach(desenhar);
});
