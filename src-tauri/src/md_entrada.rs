//! Leitura de Markdown: para HTML (rumo ao PDF) e para o modelo (rumo ao Word).

use crate::modelo::*;
use comrak::nodes::{ListType, Node, NodeValue, TableAlignment};
use comrak::{format_html, parse_document, Arena, Options};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub fn decodificar(bytes: &[u8]) -> String {
    if let Some((enc, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return enc.decode(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

fn opcoes() -> Options<'static> {
    let mut o = Options::default();
    o.extension.table = true;
    o.extension.strikethrough = true;
    o.extension.tasklist = true;
    o.extension.autolink = true;
    o.extension.footnotes = true;
    o.extension.front_matter_delimiter = Some("---".into());
    // O HTML embutido é mantido; a página de impressão não executa scripts nem acessa a rede.
    o.render.r#unsafe = true;
    o
}

pub fn para_html(md: &str) -> Result<String, String> {
    let arena = Arena::new();
    let raiz = parse_document(&arena, md, &opcoes());
    let mut s = String::new();
    format_html(raiz, &opcoes(), &mut s).map_err(|_| "Não foi possível interpretar o Markdown.".to_string())?;
    // Caixas de tarefa viram letras, para continuarem no texto do PDF.
    let caixa = regex::Regex::new(r#"<input type="checkbox"([^>]*)>\s*"#).unwrap();
    let troca = |c: &regex::Captures| if c[1].contains("checked") { "☑ " } else { "☐ " };
    let s = caixa.replace_all(&s, troca).into_owned();
    // Estas marcas podem abrir endereços mesmo sem scripts. Com outro nome, não fazem nada.
    let perigosas = regex::Regex::new(r"(?i)<(/?)(meta|link|base|iframe|frame|frameset|object|embed)\b").unwrap();
    let s = perigosas.replace_all(&s, "<${1}x-$2").into_owned();
    // Link para outro arquivo não funciona dentro do PDF: fica só o texto dele.
    let link = regex::Regex::new(r#"<a href="([^"]*)""#).unwrap();
    let externo = |u: &str| u.starts_with('#') || u.starts_with("mailto:") || u.contains("://");
    Ok(link.replace_all(&s, |c: &regex::Captures| if externo(&c[1]) { c[0].to_string() } else { "<a".into() }).into_owned())
}

/// Resolve o endereço de uma imagem para um arquivo local. `None` se for da internet.
pub fn caminho_local(url: &str, pasta: &Path) -> Option<PathBuf> {
    let limpo = url.split(['?', '#']).next().unwrap_or(url);
    let texto = percent_encoding::percent_decode_str(limpo).decode_utf8_lossy().into_owned();
    let minusculo = texto.to_lowercase();
    if minusculo.starts_with("file://") {
        let t = &texto[7..];
        let t = if t.starts_with('/') && t.get(2..3) == Some(":") { &t[1..] } else { t };
        // file://servidor/... abriria uma conexão de rede
        return t.get(1..2).filter(|c| *c == ":").map(|_| PathBuf::from(t));
    }
    // "//servidor", "\\\\servidor" e misturas das duas barras são endereços de rede no Windows.
    let barras = texto.trim_start().replace('/', "\\");
    if minusculo.contains("://") || barras.starts_with("\\\\") || barras.starts_with("\\?") {
        return None;
    }
    let p = Path::new(&texto);
    Some(if p.is_absolute() { p.to_path_buf() } else { pasta.join(p) })
}

pub fn bytes_da_imagem(url: &str, pasta: &Path) -> Result<Vec<u8>, String> {
    if let Some(resto) = url.strip_prefix("data:") {
        use base64::Engine;
        let dados = resto.split_once(";base64,").map(|x| x.1).ok_or("imagem embutida inválida")?;
        return base64::engine::general_purpose::STANDARD
            .decode(dados.split_whitespace().collect::<String>())
            .map_err(|_| "imagem embutida inválida".into());
    }
    match caminho_local(url, pasta) {
        None => Err(format!("A imagem {url} está na internet e ficou de fora, pois o programa não acessa a rede.")),
        Some(p) => std::fs::read(&p).map_err(|_| format!("A imagem {url} não foi encontrada e ficou de fora.")),
    }
}

struct Leitor<'a> {
    pasta: &'a Path,
    notas: HashMap<String, Vec<Trecho>>,
    avisos: Vec<String>,
}

pub fn para_modelo(md: &str, pasta: &Path) -> (Vec<Bloco>, Vec<String>) {
    let arena = Arena::new();
    let raiz = parse_document(&arena, md, &opcoes());
    let mut l = Leitor { pasta, notas: HashMap::new(), avisos: vec![] };
    for n in raiz.descendants() {
        let nome = match &n.data().value {
            NodeValue::FootnoteDefinition(d) => d.name.clone(),
            _ => continue,
        };
        let mut t = vec![];
        for (i, p) in n.children().enumerate() {
            if i > 0 {
                t.push(Trecho::novo(" "));
            }
            t.extend(l.linha(p, &Trecho::default()));
        }
        l.notas.insert(nome, t);
    }
    let b = l.blocos(raiz);
    (b, l.avisos)
}

impl Leitor<'_> {
    fn blocos<'n>(&mut self, pai: Node<'n>) -> Vec<Bloco> {
        let mut r = vec![];
        for n in pai.children() {
            let valor = n.data().value.clone();
            match valor {
                NodeValue::Paragraph => r.push(Bloco::Paragrafo(self.linha(n, &Trecho::default()))),
                NodeValue::Heading(h) => r.push(Bloco::Titulo(h.level, self.linha(n, &Trecho::default()))),
                NodeValue::ThematicBreak(_) => r.push(Bloco::Regua),
                NodeValue::CodeBlock(c) => r.push(Bloco::Codigo(c.literal.trim_end_matches('\n').to_string())),
                NodeValue::BlockQuote | NodeValue::MultilineBlockQuote(_) | NodeValue::Alert(_) => {
                    let b = self.blocos(n);
                    r.push(Bloco::Citacao(b))
                }
                NodeValue::List(l) => {
                    let itens = n.children().map(|i| self.item(i)).collect();
                    r.push(Bloco::Lista(Lista {
                        ordenada: l.list_type == ListType::Ordered,
                        inicio: l.start,
                        itens,
                    }))
                }
                NodeValue::Table(t) => {
                    let linhas = n
                        .children()
                        .map(|l| l.children().map(|c| self.linha(c, &Trecho::default())).collect())
                        .collect();
                    let alinhamentos = t
                        .alignments
                        .iter()
                        .map(|a| match a {
                            TableAlignment::Center => Alinhamento::Centro,
                            TableAlignment::Right => Alinhamento::Direita,
                            _ => Alinhamento::Padrao,
                        })
                        .collect();
                    r.push(Bloco::Tabela { linhas, alinhamentos })
                }
                NodeValue::HtmlBlock(h) => {
                    let (blocos, avisos) = self.html(&h.literal);
                    self.avisos.extend(avisos);
                    r.extend(blocos);
                }
                NodeValue::FrontMatter(_) | NodeValue::FootnoteDefinition(_) => {}
                _ => r.extend(self.blocos(n)),
            }
        }
        r
    }

    /// HTML solto dentro do Markdown vira Markdown e passa pelo mesmo caminho.
    fn html(&self, html: &str) -> (Vec<Bloco>, Vec<String>) {
        if html.trim_start().starts_with("<!--") {
            return (vec![], vec![]);
        }
        match htmd::HtmlToMarkdown::builder().skip_tags(vec!["script", "style"]).build().convert(html) {
            // Sem "<" não há risco de cair aqui de novo com o mesmo conteúdo.
            Ok(md) if !md.trim().is_empty() && !md.contains('<') => para_modelo(&md, self.pasta),
            _ => (vec![], vec![]),
        }
    }

    fn item<'n>(&mut self, n: Node<'n>) -> Vec<Bloco> {
        let marca = match &n.data().value {
            NodeValue::TaskItem(t) => Some(if t.symbol.is_some() { "☑ " } else { "☐ " }),
            _ => None,
        };
        let mut b = self.blocos(n);
        if let Some(m) = marca {
            match b.first_mut() {
                Some(Bloco::Paragrafo(t)) => t.insert(0, Trecho::novo(m)),
                _ => b.insert(0, Bloco::Paragrafo(vec![Trecho::novo(m)])),
            }
        }
        b
    }

    fn linha<'n>(&mut self, pai: Node<'n>, estilo: &Trecho) -> Vec<Trecho> {
        let mut r = vec![];
        for n in pai.children() {
            let com = |texto: String| Trecho { texto, ..estilo.clone() };
            let valor = n.data().value.clone();
            match valor {
                NodeValue::Text(t) => r.push(com(t.to_string())),
                NodeValue::SoftBreak => r.push(com(" ".into())),
                NodeValue::LineBreak => r.push(com("\n".into())),
                NodeValue::Code(c) => r.push(Trecho { texto: c.literal, codigo: true, ..estilo.clone() }),
                NodeValue::Strong(_) => r.extend(self.linha(n, &Trecho { negrito: true, ..estilo.clone() })),
                NodeValue::Emph(_) => r.extend(self.linha(n, &Trecho { italico: true, ..estilo.clone() })),
                NodeValue::Strikethrough(_) => r.extend(self.linha(n, &Trecho { riscado: true, ..estilo.clone() })),
                NodeValue::Link(l) => r.extend(self.linha(n, &Trecho { link: Some(l.url), ..estilo.clone() })),
                NodeValue::Image(l) => {
                    let alt = texto_puro(&self.linha(n, &Trecho::default()));
                    match bytes_da_imagem(&l.url, self.pasta) {
                        Ok(b) => match preparar_imagem(b, &alt) {
                            Some(i) => r.push(Trecho { imagem: Some(i), ..Default::default() }),
                            None => {
                                self.avisos.push(format!("A imagem {} está em um formato que o Word não aceita e ficou de fora.", l.url));
                                r.push(com(format!("[imagem: {alt}]")));
                            }
                        },
                        Err(e) => {
                            self.avisos.push(e);
                            r.push(com(format!("[imagem: {alt}]")));
                        }
                    }
                }
                NodeValue::FootnoteReference(f) => {
                    let nota = self.notas.get(&f.name).cloned().unwrap_or_default();
                    r.push(Trecho { nota: Some(nota), ..Default::default() })
                }
                NodeValue::HtmlInline(h) => {
                    if h.to_lowercase().starts_with("<br") {
                        r.push(com("\n".into()))
                    }
                }
                NodeValue::Raw(t) => r.push(com(t)),
                NodeValue::Math(m) => r.push(Trecho { texto: m.literal, codigo: true, ..estilo.clone() }),
                _ => r.extend(self.linha(n, estilo)),
            }
        }
        r
    }
}
