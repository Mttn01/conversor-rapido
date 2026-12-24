//! Gravação do modelo em Word (.docx).

use crate::modelo::*;
use docx_rs::*;
use std::io::{Cursor, Read, Write};

const LARGURA_TEXTO: usize = 9638; // A4 com margens de 2 cm, em vigésimos de ponto
const EMU_POR_PONTO: f32 = 12700.0;
const MAX_LARGURA: f32 = 481.0;
const MAX_ALTURA: f32 = 680.0;

struct Gravador {
    doc: Docx,
    prox_lista: usize,
}

#[derive(Clone, Copy, Default)]
struct Contexto {
    recuo: i32,
    nivel: usize,
    citacao: bool,
}

pub fn gravar(blocos: &[Bloco]) -> Result<Vec<u8>, String> {
    let fonte = |f: &str| RunFonts::new().ascii(f).hi_ansi(f).cs(f).east_asia(f);
    let mut doc = Docx::new()
        .page_size(11906, 16838)
        .page_margin(PageMargin { top: 1134, left: 1134, bottom: 1134, right: 1134, header: 708, footer: 708, gutter: 0 })
        .default_fonts(fonte("Calibri"))
        .default_size(22);
    for (n, tam) in [(1usize, 36), (2, 30), (3, 26), (4, 24), (5, 22), (6, 22)] {
        doc = doc.add_style(
            Style::new(format!("Heading{n}"), StyleType::Paragraph)
                .name(format!("heading {n}"))
                .based_on("Normal")
                .next("Normal")
                .q_format(true)
                .ui_priority(9)
                .size(tam)
                .bold()
                .color("1F3A5F")
                .line_spacing(LineSpacing::new().before(280).after(100))
                .outline_lvl(n - 1),
        );
    }
    doc = doc
        .add_style(
            Style::new("Quote", StyleType::Paragraph)
                .name("Quote")
                .based_on("Normal")
                .q_format(true)
                .italic()
                .color("505050")
                .line_spacing(LineSpacing::new().after(120)),
        )
        .add_style(
            Style::new("Codigo", StyleType::Paragraph)
                .name("Código")
                .based_on("Normal")
                .fonts(fonte("Consolas"))
                .size(19)
                .line_spacing(LineSpacing::new().after(0)),
        );
    doc = doc.add_style(Style::new("CodigoTexto", StyleType::Character).name("Código Texto").fonts(fonte("Consolas")).size(20));
    let mut g = Gravador { doc, prox_lista: 2 };
    for p in g.blocos(blocos, Contexto::default()) {
        g.doc = match p {
            Peca::P(p) => g.doc.add_paragraph(*p),
            Peca::T(t) => g.doc.add_table(*t),
        };
    }
    let mut c = Cursor::new(Vec::new());
    g.doc.pack(&mut c).map_err(|e| format!("Não foi possível montar o arquivo do Word ({e})."))?;
    ajustar_pacote(&c.into_inner()).map_err(|e| format!("Não foi possível montar o arquivo do Word ({e})."))
}

enum Peca {
    P(Box<Paragraph>),
    T(Box<Table>),
}

impl Gravador {
    fn paragrafo(&self, c: Contexto) -> Paragraph {
        let p = Paragraph::new();
        let p = if c.citacao { p.style("Quote") } else { p.line_spacing(LineSpacing::new().after(140)) };
        if c.recuo > 0 {
            p.indent(Some(c.recuo), None, None, None)
        } else {
            p
        }
    }

    fn blocos(&mut self, blocos: &[Bloco], c: Contexto) -> Vec<Peca> {
        let mut r = vec![];
        for b in blocos {
            match b {
                Bloco::Titulo(n, t) => {
                    let p = Paragraph::new().style(&format!("Heading{}", (*n).clamp(1, 6))).keep_next(true);
                    r.push(Peca::P(Box::new(self.trechos(p, t))));
                }
                Bloco::Paragrafo(t) => {
                    let p = self.paragrafo(c);
                    r.push(Peca::P(Box::new(self.trechos(p, t))));
                }
                Bloco::Codigo(t) => {
                    for l in t.split('\n') {
                        let run = Run::new()
                            .add_text(l.replace('\t', "    "))
                            .shading(Shading::new().shd_type(ShdType::Clear).color("auto").fill("F2F2F2"));
                        let mut p = Paragraph::new().style("Codigo").add_run(run);
                        if c.recuo > 0 {
                            p = p.indent(Some(c.recuo), None, None, None);
                        }
                        r.push(Peca::P(Box::new(p)));
                    }
                    r.push(Peca::P(Box::new(Paragraph::new().line_spacing(LineSpacing::new().after(60)))));
                }
                Bloco::Citacao(b) => {
                    r.extend(self.blocos(b, Contexto { recuo: c.recuo + 500, citacao: true, ..c }));
                }
                Bloco::Regua => {
                    let p = Paragraph::new()
                        .align(AlignmentType::Center)
                        .add_run(Run::new().add_text("—".repeat(20)).color("A0A0A0"));
                    r.push(Peca::P(Box::new(p)));
                }
                Bloco::Lista(l) => r.extend(self.lista(l, c)),
                Bloco::Tabela { linhas, alinhamentos } => {
                    r.push(Peca::T(Box::new(self.tabela(linhas, alinhamentos))));
                    // O Word gruda tabelas vizinhas se não houver parágrafo entre elas.
                    r.push(Peca::P(Box::new(Paragraph::new().line_spacing(LineSpacing::new().after(60)))));
                }
            }
        }
        r
    }

    /// Cada lista tem numeração própria, para recomeçar do número certo.
    fn lista(&mut self, l: &Lista, c: Contexto) -> Vec<Peca> {
        let id = self.prox_lista;
        self.prox_lista += 1;
        let nivel = c.nivel.min(8);
        let mut a = AbstractNumbering::new(id);
        for n in 0..9usize {
            let (formato, texto) = if l.ordenada {
                (["decimal", "lowerLetter", "lowerRoman"][n % 3], format!("%{}.", n + 1))
            } else {
                ("bullet", ["•", "◦", "▪"][n % 3].to_string())
            };
            let inicio = if n == nivel { l.inicio } else { 1 };
            a = a.add_level(
                Level::new(n, Start::new(inicio), NumberFormat::new(formato), LevelText::new(texto), LevelJc::new("left"))
                    .indent(Some(360 * (n as i32 + 1) + 60), Some(SpecialIndentType::Hanging(360)), None, None),
            );
        }
        let doc = std::mem::take(&mut self.doc);
        self.doc = doc.add_abstract_numbering(a).add_numbering(Numbering::new(id, id));

        let dentro = Contexto { recuo: 360 * (nivel as i32 + 1) + 60, nivel: nivel + 1, ..c };
        let mut r = vec![];
        for item in &l.itens {
            let marcado = Paragraph::new()
                .line_spacing(LineSpacing::new().after(60))
                .numbering(NumberingId::new(id), IndentLevel::new(nivel));
            let resto = match item.first() {
                Some(Bloco::Paragrafo(t)) => {
                    r.push(Peca::P(Box::new(self.trechos(marcado, t))));
                    &item[1..]
                }
                _ => {
                    r.push(Peca::P(Box::new(marcado)));
                    &item[..]
                }
            };
            r.extend(self.blocos(resto, dentro));
        }
        r
    }

    fn tabela(&mut self, linhas: &[Vec<Vec<Trecho>>], alinhamentos: &[Alinhamento]) -> Table {
        let n = linhas.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let pesos: Vec<usize> = (0..n)
            .map(|j| {
                let maior = linhas.iter().filter_map(|l| l.get(j)).map(|c| texto_puro(c).chars().count()).max();
                maior.unwrap_or(0).clamp(8, 45)
            })
            .collect();
        let soma: usize = pesos.iter().sum();
        let grade: Vec<usize> = pesos.iter().map(|p| LARGURA_TEXTO * p / soma).collect();
        let vazio = vec![];
        let mut rows = vec![];
        for (i, l) in linhas.iter().enumerate() {
            let mut cel = vec![];
            for j in 0..n {
                let mut t = l.get(j).unwrap_or(&vazio).clone();
                if i == 0 {
                    t.iter_mut().for_each(|x| x.negrito = true);
                }
                let mut p = Paragraph::new().line_spacing(LineSpacing::new().before(40).after(40));
                match alinhamentos.get(j) {
                    Some(Alinhamento::Centro) => p = p.align(AlignmentType::Center),
                    Some(Alinhamento::Direita) => p = p.align(AlignmentType::Right),
                    _ => {}
                }
                let mut c = TableCell::new().width(grade[j], WidthType::Dxa).add_paragraph(self.trechos(p, &t));
                if i == 0 {
                    c = c.shading(Shading::new().shd_type(ShdType::Clear).color("auto").fill("E8EDF3"));
                }
                cel.push(c);
            }
            rows.push(TableRow::new(cel).cant_split());
        }
        let mut t = Table::new(rows).set_grid(grade).width(LARGURA_TEXTO, WidthType::Dxa);
        for pos in [
            TableBorderPosition::Top,
            TableBorderPosition::Bottom,
            TableBorderPosition::Left,
            TableBorderPosition::Right,
            TableBorderPosition::InsideH,
            TableBorderPosition::InsideV,
        ] {
            t = t.set_border(TableBorder::new(pos).size(4).color("A6A6A6"));
        }
        t
    }

    fn trechos(&mut self, mut p: Paragraph, t: &[Trecho]) -> Paragraph {
        for x in compactar(t.to_vec()) {
            if let Some(n) = &x.nota {
                let conteudo = self.trechos(Paragraph::new(), n);
                p = p.add_run(Run::new().add_footnote_reference(Footnote::new().add_content(conteudo)));
                continue;
            }
            if let Some(i) = &x.imagem {
                if let Some(pic) = figura(i) {
                    p = p.add_run(Run::new().add_image(pic));
                }
                continue;
            }
            let run = estilo(&x);
            p = match &x.link {
                Some(u) if u.contains(':') => {
                    let run = run.color("0563C1").underline("single");
                    p.add_hyperlink(Hyperlink::new(u.clone(), HyperlinkType::External).add_run(run))
                }
                _ => p.add_run(run),
            };
        }
        p
    }
}

fn estilo(x: &Trecho) -> Run {
    let mut r = Run::new();
    for (i, parte) in x.texto.split('\n').enumerate() {
        if i > 0 {
            r = r.add_break(BreakType::TextWrapping);
        }
        r = r.add_text(limpar_xml(parte));
    }
    if x.negrito {
        r = r.bold();
    }
    if x.italico {
        r = r.italic();
    }
    if x.riscado {
        r = r.strike();
    }
    if x.codigo {
        r = r.style("CodigoTexto");
    }
    r
}

/// Caracteres de controle tornam o .docx inválido.
fn limpar_xml(t: &str) -> String {
    t.chars().filter(|c| *c == '\t' || (*c >= ' ' && *c != '\u{FFFE}' && *c != '\u{FFFF}')).collect()
}

fn figura(i: &Imagem) -> Option<Pic> {
    let (w, h) = image::ImageReader::new(Cursor::new(&i.bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let mut larg = i.largura_pt.unwrap_or(w as f32 * 0.75).min(MAX_LARGURA);
    let mut alt = larg * h as f32 / w as f32;
    if alt > MAX_ALTURA {
        larg *= MAX_ALTURA / alt;
        alt = MAX_ALTURA;
    }
    Some(Pic::new_with_dimensions(i.bytes.clone(), w, h).size((larg * EMU_POR_PONTO) as u32, (alt * EMU_POR_PONTO) as u32))
}

/// O docx-rs grava toda imagem como .png. Aqui os JPEG recebem o nome certo,
/// o que evita recodificar fotos e multiplicar o tamanho do arquivo.
fn ajustar_pacote(dados: &[u8]) -> zip::result::ZipResult<Vec<u8>> {
    let mut entrada = zip::ZipArchive::new(Cursor::new(dados))?;
    let mut partes: Vec<(String, Vec<u8>)> = vec![];
    for i in 0..entrada.len() {
        let mut f = entrada.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let mut v = vec![];
        f.read_to_end(&mut v)?;
        partes.push((f.name().to_string(), v));
    }
    let mut trocas = vec![];
    for (nome, v) in &mut partes {
        if nome.starts_with("word/media/") && v.starts_with(&[0xFF, 0xD8]) {
            let novo = nome.replace(".png", ".jpeg");
            trocas.push((nome.trim_start_matches("word/").to_string(), novo.trim_start_matches("word/").to_string()));
            *nome = novo;
        }
    }
    let opcoes = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut saida = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (nome, mut v) in partes {
        if nome == "[Content_Types].xml" && !trocas.is_empty() {
            let t = String::from_utf8_lossy(&v).into_owned();
            if !t.contains("Extension=\"jpeg\"") {
                let i = t.find("<Default").or_else(|| t.find("<Override")).unwrap_or(t.len());
                v = format!("{}<Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>{}", &t[..i], &t[i..]).into_bytes();
            }
        } else if nome.ends_with(".rels") && !trocas.is_empty() {
            let mut t = String::from_utf8_lossy(&v).into_owned();
            for (a, b) in &trocas {
                t = t.replace(&format!("\"{a}\""), &format!("\"{b}\""));
            }
            v = t.into_bytes();
        }
        saida.start_file(nome, opcoes)?;
        saida.write_all(&v)?;
    }
    Ok(saida.finish()?.into_inner())
}
