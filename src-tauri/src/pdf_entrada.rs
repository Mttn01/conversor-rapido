//! Leitura de PDF para o modelo.
//!
//! O PDF só guarda letras em posições. Títulos, listas, tabelas e parágrafos são
//! deduzidos por tamanho, alinhamento, linhas desenhadas e espaços.

use crate::modelo::*;
use pdfium_render::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

static PDFIUM: OnceLock<Result<Pdfium, String>> = OnceLock::new();

pub fn pdfium(dll: &Path) -> Result<&'static Pdfium, String> {
    PDFIUM
        .get_or_init(|| {
            Pdfium::bind_to_library(dll)
                .map(Pdfium::new)
                .map_err(|_| "O componente que lê PDF (pdfium.dll) não foi encontrado. Reinstale o programa.".to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub struct Lido {
    pub blocos: Vec<Bloco>,
    pub avisos: Vec<String>,
}

#[derive(Clone, Debug)]
struct Letra {
    c: char,
    x0: f32,
    x1: f32,
    base: f32,
    tam: f32,
    negrito: bool,
    italico: bool,
    mono: bool,
    link: Option<Rc<str>>,
}

/// Pedaço contínuo de texto em uma linha.
#[derive(Clone, Debug)]
struct Frag {
    letras: Vec<Letra>,
    x0: f32,
    x1: f32,
    base: f32,
    tam: f32,
}

#[derive(Clone, Copy, Debug)]
struct Caixa {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

/// Aresta desenhada: `p` é a posição fixa, `a..b` a extensão.
#[derive(Clone, Copy, Debug)]
struct Aresta {
    p: f32,
    a: f32,
    b: f32,
}

#[derive(Default)]
struct Pagina {
    largura: f32,
    altura: f32,
    letras: Vec<Letra>,
    horiz: Vec<Aresta>,
    vert: Vec<Aresta>,
    pontos: Vec<Caixa>,
    imagens: Vec<(Caixa, Imagem)>,
    maior_imagem: f32,
    desenhos: usize,
    giradas: usize,
}

struct Grade {
    caixa: Caixa,
    linhas: Vec<Vec<Vec<Trecho>>>,
    alinhamentos: Vec<Alinhamento>,
}

enum Item {
    Linha(Linha),
    Tabela(Grade),
    Imagem(Imagem),
}

struct Linha {
    f: Frag,
    /// Limite direito da coluna em que a linha está.
    direita: f32,
    marcador: Option<Marcador>,
    pagina: usize,
}

#[derive(Clone, Debug, PartialEq)]
struct Marcador {
    ordenada: bool,
    numero: usize,
    x: f32,
}

pub fn abrir<'a>(dll: &Path, bytes: &'a [u8]) -> Result<PdfDocument<'a>, String> {
    let doc = pdfium(dll)?.load_pdf_from_byte_slice(bytes, None).map_err(explicar)?;
    if doc.pages().len() == 0 {
        return Err("Este PDF não tem nenhuma página.".into());
    }
    Ok(doc)
}

pub fn ler(dll: &Path, bytes: &[u8], progresso: &dyn Fn(f32)) -> Result<Lido, String> {
    let doc = abrir(dll, bytes)?;
    let n = doc.pages().len() as usize;
    let mut paginas = vec![];
    for (i, p) in doc.pages().iter().enumerate() {
        paginas.push(ler_pagina(&doc, &p));
        progresso(0.85 * (i + 1) as f32 / n as f32);
    }
    interpretar(paginas)
}

fn explicar(e: PdfiumError) -> String {
    match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            "Este PDF está protegido por senha. Remova a senha no programa que o criou e tente de novo.".into()
        }
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::SecurityError) => {
            "Este PDF usa uma proteção que o programa não consegue abrir.".into()
        }
        _ => "Este arquivo está danificado ou não é um PDF de verdade.".into(),
    }
}

// ---------------------------------------------------------------- leitura crua

fn ler_pagina(doc: &PdfDocument, p: &PdfPage) -> Pagina {
    let mut r = Pagina { largura: p.width().value, altura: p.height().value, ..Default::default() };
    let mut links: Vec<(PdfRect, Rc<str>)> = vec![];
    for l in p.links().iter() {
        let uri = l.action().and_then(|a| a.as_uri_action().and_then(|u| u.uri().ok()));
        if let (Some(u), Ok(b)) = (uri, l.rect()) {
            links.push((b, u.into()));
        }
    }
    if let Ok(texto) = p.text() {
        for c in texto.chars().iter() {
            let Some(ch) = c.unicode_char() else { continue };
            if ch.is_control() && ch != '\u{2}' {
                continue;
            }
            // Itálico simulado aparece como letra inclinada em até uns 20 graus; só o resto é texto girado.
            if c.angle_degrees().is_ok_and(|a| { let a = a.rem_euclid(360.0); a > 30.0 && a < 330.0 }) {
                r.giradas += 1;
                continue;
            }
            let (Ok(b), Ok((_, y))) = (c.loose_bounds(), c.origin()) else { continue };
            let nome = c.font_name().to_lowercase();
            let peso = matches!(
                c.font_weight(),
                Some(PdfFontWeight::Weight600 | PdfFontWeight::Weight700Bold | PdfFontWeight::Weight800 | PdfFontWeight::Weight900)
            );
            let meio = (PdfPoints::new((b.left().value + b.right().value) / 2.0), PdfPoints::new(y.value + 1.0));
            r.letras.push(Letra {
                link: links.iter().find(|l| l.0.contains(meio.0, meio.1)).map(|l| l.1.clone()),
                c: ch,
                x0: b.left().value,
                x1: b.right().value,
                base: y.value,
                tam: c.scaled_font_size().value.abs().max(1.0),
                negrito: peso || ["bold", "negrito", "black", "heavy", "-bd"].iter().any(|k| nome.contains(k)),
                italico: c.font_is_italic() || nome.contains("italic") || nome.contains("oblique"),
                mono: c.font_is_fixed_pitch() || ["mono", "consol", "courier"].iter().any(|k| nome.contains(k)),
            });
        }
    }
    for o in p.objects().iter() {
        ler_objeto(doc, &o, None, &mut r);
    }
    r
}

fn ler_objeto(doc: &PdfDocument, o: &PdfPageObject, m: Option<PdfMatrix>, r: &mut Pagina) {
    let caixa = || {
        let b = o.bounds().ok()?.to_rect();
        let b = m.map_or(b, |m| b.transform(m));
        Some(Caixa { x0: b.left().value, y0: b.bottom().value, x1: b.right().value, y1: b.top().value })
    };
    if let Some(f) = o.as_x_object_form_object() {
        if m.is_none() {
            let matriz = f.matrix().ok();
            for i in f.iter() {
                ler_objeto(doc, &i, matriz, r);
            }
        }
        return;
    }
    let Some(b) = caixa() else { return };
    let (l, a) = (b.x1 - b.x0, b.y1 - b.y0);
    if let Some(i) = o.as_image_object() {
        let area = (l * a).abs() / (r.largura * r.altura).max(1.0);
        r.maior_imagem = r.maior_imagem.max(area);
        if l < 12.0 || a < 12.0 {
            // Alguns programas desenham o marcador de lista como uma imagem minúscula.
            if l > 1.2 && a > 1.2 && l < 12.0 && a < 12.0 {
                r.pontos.push(b);
            }
            return;
        }
        if let Some(mut img) = extrair_imagem(doc, i) {
            img.largura_pt = Some(l);
            r.imagens.push((b, img));
        }
        return;
    }
    // Marcador em fonte de símbolos que o PDF não associa a nenhuma letra.
    if o.as_text_object().is_some() {
        let tem_letra = |x: &Letra| x.x0 < b.x1 && x.x1 > b.x0 && x.base > b.y0 - 2.0 && x.base < b.y1 + 2.0;
        if (1.2..9.0).contains(&l) && (1.2..9.0).contains(&a) && !r.letras.iter().any(tem_letra) {
            r.pontos.push(b);
        }
        return;
    }
    let Some(p) = o.as_path_object() else { return };
    if a <= 2.6 && l > 5.0 {
        r.horiz.push(Aresta { p: (b.y0 + b.y1) / 2.0, a: b.x0, b: b.x1 });
    } else if l <= 2.6 && a > 5.0 {
        r.vert.push(Aresta { p: (b.x0 + b.x1) / 2.0, a: b.y0, b: b.y1 });
    } else if l < 8.0 && a < 8.0 {
        if l > 1.2 && (l - a).abs() < 1.2 {
            r.pontos.push(b);
        }
    } else if l * a > 0.5 * r.largura * r.altura {
        // fundo da página
    } else {
        let Ok(mut matriz) = p.matrix() else { return };
        if let Some(m) = m {
            matriz = matriz.multiply(m);
        }
        let (mut ant, mut ini) = ((0.0, 0.0), (0.0, 0.0));
        let mut retas = 0;
        let mut curvas = 0;
        let mut aresta = |p: (f32, f32), q: (f32, f32)| {
            if (p.1 - q.1).abs() < 0.8 && (p.0 - q.0).abs() > 5.0 {
                r.horiz.push(Aresta { p: p.1, a: p.0.min(q.0), b: p.0.max(q.0) });
                retas += 1;
            } else if (p.0 - q.0).abs() < 0.8 && (p.1 - q.1).abs() > 5.0 {
                r.vert.push(Aresta { p: p.0, a: p.1.min(q.1), b: p.1.max(q.1) });
                retas += 1;
            }
        };
        for s in p.segments().transform(matriz).iter() {
            let q = (s.x().value, s.y().value);
            match s.segment_type() {
                PdfPathSegmentType::MoveTo => ini = q,
                PdfPathSegmentType::LineTo => aresta(ant, q),
                _ => curvas += 1,
            }
            ant = q;
            if s.is_close() {
                aresta(q, ini);
                ant = ini;
            }
        }
        if curvas > 0 || retas == 0 {
            r.desenhos += 1;
        }
    }
}

fn extrair_imagem(doc: &PdfDocument, i: &PdfPageImageObject) -> Option<Imagem> {
    let filtros: Vec<String> = i.filters().iter().map(|f| f.name().to_string()).collect();
    if filtros == ["DCTDecode"] {
        if let Ok(b) = i.get_raw_image_data() {
            if b.starts_with(&[0xFF, 0xD8]) {
                return Some(Imagem { bytes: b, ext: "jpg", alt: "Imagem".into(), largura_pt: None });
            }
        }
    }
    let img = i
        .width()
        .and_then(|w| i.get_processed_image_with_width(doc, w))
        .or_else(|_| i.get_raw_image())
        .ok()?;
    let mut v = std::io::Cursor::new(Vec::new());
    img.write_to(&mut v, image::ImageFormat::Png).ok()?;
    Some(Imagem { bytes: v.into_inner(), ext: "png", alt: "Imagem".into(), largura_pt: None })
}

// ---------------------------------------------------------------- interpretação

fn interpretar(mut paginas: Vec<Pagina>) -> Result<Lido, String> {
    let mut avisos = vec![];
    let visiveis = |p: &Pagina| p.letras.iter().filter(|l| !l.c.is_whitespace()).count();
    let escaneadas: Vec<usize> = paginas
        .iter()
        .enumerate()
        .filter(|(_, p)| visiveis(p) < 15 && p.maior_imagem > 0.45)
        .map(|(i, _)| i + 1)
        .collect();
    let total: usize = paginas.iter().map(visiveis).sum();
    let com_texto = paginas.iter().filter(|p| visiveis(p) >= 15).count();
    if !escaneadas.is_empty() && com_texto == 0 {
        return Err("Este PDF parece escaneado: as páginas são fotos, sem texto para copiar. O programa não lê esse tipo de arquivo.".into());
    }
    if total == 0 {
        let giradas: usize = paginas.iter().map(|p| p.giradas).sum();
        return Err(if giradas > 0 {
            "O texto deste PDF está girado e o programa não consegue lê-lo.".into()
        } else {
            "Este PDF não tem texto para converter.".to_string()
        });
    }
    if !escaneadas.is_empty() {
        let l: Vec<String> = escaneadas.iter().map(ToString::to_string).collect();
        avisos.push(format!("Páginas escaneadas, sem texto para ler (entraram só como imagem): {}.", l.join(", ")));
    }
    let ilegiveis: usize = paginas
        .iter()
        .flat_map(|p| &p.letras)
        .filter(|l| l.c == '\u{FFFD}' || ('\u{E000}'..='\u{F8FF}').contains(&l.c))
        .count();
    if ilegiveis * 5 > total {
        return Err("As letras deste PDF estão codificadas de um jeito que não permite recuperar o texto.".into());
    }
    if paginas.iter().map(|p| p.giradas).sum::<usize>() > 0 {
        avisos.push("Textos girados (como marca d'água) ficaram de fora.".into());
    }
    if paginas.iter().map(|p| p.desenhos).sum::<usize>() > 12 {
        avisos.push("Gráficos ou desenhos feitos com linhas não são transferidos, só imagens.".into());
    }

    let corpo = tamanho_comum(&paginas);
    let mut itens: Vec<Item> = vec![];
    let todos: Vec<Vec<Frag>> = paginas.iter_mut().map(|p| std::mem::take(&mut p.letras)).map(fragmentos).collect();
    let repetidos = cabecalhos_rodapes(&todos, &paginas);
    if !repetidos.is_empty() {
        avisos.push("Cabeçalhos e rodapés repetidos foram retirados do texto.".into());
    }
    for (n, (p, frags)) in paginas.into_iter().zip(todos).enumerate() {
        let frags = frags
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !repetidos.contains(&(n, *i)))
            .map(|(_, f)| f)
            .collect();
        montar_pagina(n, p, frags, &mut itens);
    }
    let blocos = montar_blocos(itens, corpo);
    if blocos.is_empty() {
        return Err("Este PDF não tem texto para converter.".into());
    }
    Ok(Lido { blocos, avisos })
}

fn chave(t: f32) -> i32 {
    (t * 2.0).round() as i32
}

fn tamanho_comum(p: &[Pagina]) -> f32 {
    // Negrito pesa menos: em documento curto, o título pode ter mais letras que o texto.
    let mut m: HashMap<i32, usize> = HashMap::new();
    for l in p.iter().flat_map(|p| &p.letras).filter(|l| !l.c.is_whitespace()) {
        *m.entry(chave(l.tam)).or_default() += if l.negrito { 1 } else { 4 };
    }
    m.into_iter().max_by_key(|x| (x.1, x.0)).map_or(11.0, |x| x.0 as f32 / 2.0)
}

impl Frag {
    fn novo(letras: Vec<Letra>) -> Option<Frag> {
        let v: Vec<&Letra> = letras.iter().filter(|l| !l.c.is_whitespace()).collect();
        if v.is_empty() {
            return None;
        }
        let mut m: BTreeMap<i32, usize> = BTreeMap::new();
        v.iter().for_each(|l| *m.entry(chave(l.tam)).or_default() += 1);
        let k = *m.iter().max_by_key(|x| x.1)?.0;
        let base = v.iter().find(|l| chave(l.tam) == k)?.base;
        let x0 = v.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
        let x1 = v.iter().map(|l| l.x1).fold(f32::MIN, f32::max);
        Some(Frag { x0, x1, base, tam: k as f32 / 2.0, letras })
    }

    fn texto(&self) -> String {
        self.letras.iter().map(|l| l.c).collect::<String>().trim().to_string()
    }

    fn todas(&self, f: impl Fn(&Letra) -> bool) -> bool {
        self.letras.iter().filter(|l| !l.c.is_whitespace()).all(f)
    }
}

/// Junta letras em fragmentos, separando onde há espaço largo (colunas e tabelas).
fn fragmentos(letras: Vec<Letra>) -> Vec<Frag> {
    let mut grupos: Vec<Vec<Letra>> = vec![];
    for l in letras {
        let junta = grupos.last().and_then(|g| g.last()).is_some_and(|u| {
            let t = u.tam.max(l.tam);
            (u.base - l.base).abs() < 0.25 * t && l.x0 - u.x1 > -0.6 * t && l.x0 - u.x1 < 1.1 * t
        });
        if junta {
            let g = grupos.last_mut().unwrap();
            let u = g.last().unwrap();
            if l.x0 - u.x1 > 0.17 * l.tam && !u.c.is_whitespace() && !l.c.is_whitespace() {
                g.push(Letra { c: ' ', ..u.clone() });
            }
            g.push(l);
        } else if !l.c.is_whitespace() {
            grupos.push(vec![l]);
        }
    }
    // O Word usa a letra "o" da fonte Courier como marcador de segundo nível.
    for g in &mut grupos {
        let resto = g.iter().skip(1).find(|l| !l.c.is_whitespace());
        if g[0].c == 'o' && g[0].mono && resto.is_none_or(|l| !l.mono && l.x0 - g[0].x1 > 0.5 * l.tam) {
            g[0].c = '◦';
            g[0].mono = false;
        }
    }
    let mut f: Vec<Frag> = grupos.into_iter().filter_map(Frag::novo).collect();
    f.sort_by(|a, b| b.base.total_cmp(&a.base).then(a.x0.total_cmp(&b.x0)));
    // Une vizinhos que chegaram fora de ordem, sobrescritos e marcadores de lista.
    let mut i = 0;
    while i < f.len() {
        let mut achou = None;
        for (j, b) in f.iter().enumerate() {
            let a = &f[i];
            if i == j || (a.base - b.base).abs() > 0.55 * a.tam.max(b.tam) {
                continue;
            }
            let vao = b.x0 - a.x1;
            let ta = a.texto();
            let limite = if marcador_de(&ta).is_some_and(|m| m.2.is_empty()) || numero_de_secao(&ta) == Some(ta.len()) { 4.5 } else { 1.0 };
            if vao > -0.4 * a.tam && vao < limite * a.tam.max(b.tam) {
                achou = Some(j);
                break;
            }
        }
        match achou {
            Some(j) => {
                let b = f.remove(j);
                if j < i {
                    i -= 1;
                }
                let mut l = std::mem::take(&mut f[i].letras);
                if b.x0 - f[i].x1 > 0.17 * b.tam && !l.last().unwrap().c.is_whitespace() {
                    l.push(Letra { c: ' ', ..l.last().unwrap().clone() });
                }
                l.extend(b.letras);
                f[i] = Frag::novo(l).unwrap();
            }
            None => i += 1,
        }
    }
    f
}

/// Linhas que se repetem na mesma altura, no topo ou no pé, em pelo menos 3 páginas.
fn cabecalhos_rodapes(todos: &[Vec<Frag>], paginas: &[Pagina]) -> HashSet<(usize, usize)> {
    let mut m: HashMap<(String, i32), Vec<(usize, usize)>> = HashMap::new();
    for (n, (fs, p)) in todos.iter().zip(paginas).enumerate() {
        for (i, f) in fs.iter().enumerate() {
            let faixa = p.altura.max(p.largura) * 0.09;
            if f.base > p.altura - faixa || f.base < faixa {
                let t: String = f.texto().chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
                // Distância até a borda mais próxima: vale também para páginas deitadas.
                let y = if f.base > p.altura / 2.0 { p.altura - f.base } else { -f.base };
                m.entry((t.replace("##", "#").replace("##", "#"), (y / 3.0).round() as i32)).or_default().push((n, i));
            }
        }
    }
    let minimo = 3.max(todos.len() / 3);
    m.into_values()
        .filter(|v| v.iter().map(|x| x.0).collect::<HashSet<_>>().len() >= minimo)
        .flatten()
        .collect()
}

/// Tamanho do número de seção ("3.1.", "2.4.1") no começo do texto.
fn numero_de_secao(t: &str) -> Option<usize> {
    let n = t.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.').count();
    let p = &t[..n];
    let partes: Vec<&str> = p.trim_end_matches('.').split('.').collect();
    let certo = partes.len() >= 2 && partes.iter().all(|x| (1..=2).contains(&x.len()));
    (certo && (n == t.len() || t[n..].starts_with(' '))).then_some(n)
}

/// (ordenada, número, resto do texto)
fn marcador_de(t: &str) -> Option<(bool, usize, &str)> {
    let mut it = t.char_indices();
    let (_, c) = it.next()?;
    let depois = it.next().map_or("", |(i, _)| &t[i..]);
    if "☐☑☒".contains(c) {
        return Some((false, 1, t)); // o quadradinho continua no texto
    }
    if "•◦▪‣●○■□–·∙".contains(c) || ('\u{F0A7}'..='\u{F0B7}').contains(&c) {
        return (depois.is_empty() || c != '–' || depois.starts_with(' ')).then(|| (false, 1, depois.trim_start()));
    }
    if (c == '-' || c == '*') && (depois.starts_with(' ') || depois.is_empty()) {
        return Some((false, 1, depois.trim_start()));
    }
    let n = t.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=3).contains(&n) && matches!(t.as_bytes().get(n), Some(b'.' | b')')) {
        let resto = &t[n + 1..];
        if resto.is_empty() || resto.starts_with(' ') {
            return Some((true, t[..n].parse().ok()?, resto.trim_start()));
        }
    }
    if c.is_ascii_lowercase() && depois.starts_with(')') && (depois.len() == 1 || depois[1..].starts_with(' ')) {
        return Some((true, (c as u8 - b'a') as usize + 1, depois[1..].trim_start()));
    }
    None
}

// ---------------------------------------------------------------- página

fn montar_pagina(n: usize, p: Pagina, mut frags: Vec<Frag>, itens: &mut Vec<Item>) {
    let mut tabelas = tabelas_com_linhas(&p, &mut frags);
    tabelas.extend(tabelas_sem_linhas(&mut frags, p.largura));

    // Marcadores desenhados como bolinha, e não como letra.
    let mut marcados: HashMap<usize, f32> = HashMap::new();
    for b in &p.pontos {
        let meio = (b.y0 + b.y1) / 2.0;
        let alvo = frags
            .iter()
            .enumerate()
            .filter(|(_, f)| meio > f.base - 0.1 * f.tam && meio < f.base + 0.8 * f.tam && f.x0 > b.x1 && f.x0 - b.x1 < 3.2 * f.tam)
            .min_by(|a, c| a.1.x0.total_cmp(&c.1.x0))
            .map(|x| x.0);
        if let Some(i) = alvo {
            marcados.insert(i, b.x0);
        }
    }

    enum Peca {
        F(Frag, Option<f32>),
        T(Grade),
        I(Imagem),
    }
    let mut pecas: Vec<(Caixa, Peca)> = vec![];
    for (i, f) in frags.into_iter().enumerate() {
        let c = Caixa { x0: f.x0, y0: f.base - 0.2 * f.tam, x1: f.x1, y1: f.base + 0.8 * f.tam };
        pecas.push((c, Peca::F(f, marcados.get(&i).copied())));
    }
    pecas.extend(tabelas.into_iter().map(|t| (t.caixa, Peca::T(t))));
    pecas.extend(p.imagens.into_iter().map(|(c, i)| (c, Peca::I(i))));

    let caixas: Vec<Caixa> = pecas.iter().map(|x| x.0).collect();
    let mut ordem = vec![];
    ordenar(&caixas, (0..caixas.len()).collect(), p.largura, &mut ordem);
    let mut vagas: Vec<Option<(Caixa, Peca)>> = pecas.into_iter().map(Some).collect();
    for (i, direita) in ordem {
        match vagas[i].take() {
            Some((_, Peca::F(f, ponto))) => {
                let t = f.texto();
                let marcador = match ponto {
                    Some(x) => Some(Marcador { ordenada: false, numero: 1, x }),
                    None => marcador_de(&t).filter(|m| !m.2.is_empty()).map(|m| Marcador { ordenada: m.0, numero: m.1, x: f.x0 }),
                };
                itens.push(Item::Linha(Linha { f, direita, marcador, pagina: n }))
            }
            Some((_, Peca::T(t))) => itens.push(Item::Tabela(t)),
            Some((_, Peca::I(i))) => itens.push(Item::Imagem(i)),
            None => {}
        }
    }
}

/// Ordem de leitura: de cima para baixo e, havendo duas colunas, a da esquerda primeiro.
fn ordenar(c: &[Caixa], mut idx: Vec<usize>, largura: f32, saida: &mut Vec<(usize, f32)>) {
    idx.sort_by(|a, b| {
        let (a, b) = (&c[*a], &c[*b]);
        // Mesma linha: esquerda primeiro
        if (a.y0 - b.y0).abs() < 2.0 { a.x0.total_cmp(&b.x0) } else { b.y1.total_cmp(&a.y1) }
    });
    // Cada lado precisa ter linhas de texto, e não só palavras soltas.
    let largo = |lado: &dyn Fn(usize) -> bool| {
        let v: Vec<f32> = idx.iter().filter(|i| lado(**i)).map(|i| c[*i].x1 - c[*i].x0).collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32 > largura * 0.18
    };
    let mut melhor: Option<(f32, usize)> = None;
    let mut x = largura * 0.3;
    while x < largura * 0.7 {
        let cruzam = idx.iter().filter(|i| c[**i].x0 < x - 4.0 && c[**i].x1 > x + 4.0).count();
        let livre = idx.iter().all(|i| !(c[*i].x0 < x && c[*i].x1 > x) || (c[*i].x0 < x - 4.0 && c[*i].x1 > x + 4.0));
        let esq = idx.iter().filter(|i| c[**i].x1 <= x).count();
        let dir = idx.iter().filter(|i| c[**i].x0 >= x).count();
        if livre && esq >= 6 && dir >= 6 && cruzam * 3 < esq + dir && largo(&|i| c[i].x1 <= x) && largo(&|i| c[i].x0 >= x) && melhor.is_none_or(|m| cruzam < m.1) {
            melhor = Some((x, cruzam));
        }
        x += 2.0;
    }
    let limite = |v: &[usize]| v.iter().map(|i| c[*i].x1).fold(0.0, f32::max);
    let Some((x, _)) = melhor else {
        let d = limite(&idx);
        saida.extend(idx.into_iter().map(|i| (i, d)));
        return;
    };
    // Itens largos (que cruzam a divisa) separam os trechos em duas colunas.
    let largo = |i: usize| c[i].x0 < x && c[i].x1 > x;
    let d = limite(&idx.iter().copied().filter(|i| largo(*i)).collect::<Vec<_>>());
    let mut inicio = 0;
    while inicio < idx.len() {
        if largo(idx[inicio]) {
            saida.push((idx[inicio], d));
            inicio += 1;
            continue;
        }
        let fim = (inicio..idx.len()).find(|j| largo(idx[*j])).unwrap_or(idx.len());
        let (e, r): (Vec<usize>, Vec<usize>) = idx[inicio..fim].iter().partition(|i| c[**i].x1 <= x);
        for lado in [e, r] {
            let d = limite(&lado);
            saida.extend(lado.into_iter().map(|i| (i, d)));
        }
        inicio = fim;
    }
}

// ---------------------------------------------------------------- tabelas

/// Une arestas quase na mesma posição e que se tocam.
fn unir(mut v: Vec<Aresta>) -> Vec<Aresta> {
    v.sort_by(|a, b| a.p.total_cmp(&b.p).then(a.a.total_cmp(&b.a)));
    let mut r: Vec<Aresta> = vec![];
    for x in v {
        match r.iter_mut().rev().take(60).find(|y| (y.p - x.p).abs() < 2.0 && x.a <= y.b + 3.0 && x.b >= y.a - 3.0) {
            Some(y) => {
                y.a = y.a.min(x.a);
                y.b = y.b.max(x.b);
            }
            None => r.push(x),
        }
    }
    r
}

fn posicoes(v: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut v: Vec<f32> = v.collect();
    v.sort_by(f32::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < 3.0);
    v
}

fn tabelas_com_linhas(p: &Pagina, frags: &mut Vec<Frag>) -> Vec<Grade> {
    let h = unir(p.horiz.clone());
    let v = unir(p.vert.clone());
    if h.len() + v.len() > 4000 {
        return vec![];
    }
    // Grupos de arestas que se cruzam.
    let mut grupo: Vec<usize> = (0..h.len() + v.len()).collect();
    fn raiz(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for (i, a) in h.iter().enumerate() {
        for (j, b) in v.iter().enumerate() {
            if b.p > a.a - 3.0 && b.p < a.b + 3.0 && a.p > b.a - 3.0 && a.p < b.b + 3.0 {
                let (x, y) = (raiz(&mut grupo, i), raiz(&mut grupo, h.len() + j));
                grupo[x] = y;
            }
        }
    }
    let mut por: BTreeMap<usize, (Vec<Aresta>, Vec<Aresta>)> = BTreeMap::new();
    for i in 0..h.len() + v.len() {
        let r = raiz(&mut grupo, i);
        let e = por.entry(r).or_default();
        if i < h.len() { e.0.push(h[i]) } else { e.1.push(v[i - h.len()]) }
    }
    let mut saida = vec![];
    for (h, v) in por.into_values() {
        let xs = posicoes(v.iter().map(|a| a.p));
        let mut ys = posicoes(h.iter().map(|a| a.p));
        ys.reverse();
        if xs.len() < 3 || ys.len() < 2 || (xs.len() - 1) * (ys.len() - 1) > 5000 {
            continue;
        }
        let (nc, nl) = (xs.len() - 1, ys.len() - 1);
        let caixa = Caixa { x0: xs[0], x1: xs[nc], y0: ys[nl], y1: ys[0] };
        let dentro = |l: &Letra| {
            let (x, y) = ((l.x0 + l.x1) / 2.0, l.base + 0.3 * l.tam);
            x > caixa.x0 && x < caixa.x1 && y > caixa.y0 && y < caixa.y1
        };
        let mut cel: Vec<Vec<Letra>> = vec![vec![]; nc * nl];
        for f in frags.iter() {
            for l in f.letras.iter().filter(|l| dentro(l)) {
                let (x, y) = ((l.x0 + l.x1) / 2.0, l.base + 0.3 * l.tam);
                let c = xs.iter().rposition(|a| *a <= x).unwrap_or(0).min(nc - 1);
                let r = ys.iter().rposition(|a| *a >= y).unwrap_or(0).min(nl - 1);
                cel[r * nc + c].push(l.clone());
            }
        }
        let cheias = cel.iter().filter(|c| !c.is_empty()).count();
        if cheias < 2 || cheias * 4 < nc * nl {
            continue; // moldura ou gráfico, não tabela
        }
        // Células mescladas: sem linha entre elas, o texto vai para a primeira.
        for r in 0..nl {
            let y = (ys[r] + ys[r + 1]) / 2.0;
            for c in (1..nc).rev() {
                let tem = v.iter().any(|a| (a.p - xs[c]).abs() < 3.0 && a.a < y && a.b > y);
                if !tem {
                    let t = std::mem::take(&mut cel[r * nc + c]);
                    cel[r * nc + c - 1].extend(t);
                }
            }
        }
        for c in 0..nc {
            let x = (xs[c] + xs[c + 1]) / 2.0;
            for r in (1..nl).rev() {
                let tem = h.iter().any(|a| (a.p - ys[r]).abs() < 3.0 && a.a < x && a.b > x);
                if !tem {
                    let t = std::mem::take(&mut cel[r * nc + c]);
                    cel[(r - 1) * nc + c].extend(t);
                }
            }
        }
        let mut alinhamentos = vec![Alinhamento::Padrao; nc];
        for (c, al) in alinhamentos.iter_mut().enumerate() {
            let caixas: Vec<(f32, f32)> = (0..nl)
                .filter_map(|r| Frag::novo(cel[r * nc + c].clone()))
                .map(|f| (f.x0 - xs[c], xs[c + 1] - f.x1))
                .collect();
            *al = alinhar(&caixas);
        }
        let mut linhas: Vec<Vec<Vec<Trecho>>> = (0..nl)
            .map(|r| (0..nc).map(|c| texto_celula(std::mem::take(&mut cel[r * nc + c]))).collect())
            .collect();
        linhas.retain(|l| l.iter().any(|c| !c.is_empty()));
        for c in (0..nc).rev() {
            if linhas.iter().all(|l| l[c].is_empty()) {
                linhas.iter_mut().for_each(|l| drop(l.remove(c)));
                alinhamentos.remove(c);
            }
        }
        saida.push(Grade { caixa, linhas, alinhamentos });
        *frags = std::mem::take(frags)
            .into_iter()
            .filter_map(|f| {
                if !f.letras.iter().any(&dentro) {
                    return Some(f);
                }
                Frag::novo(f.letras.into_iter().filter(|l| !dentro(l)).collect())
            })
            .collect();
    }
    saida
}

/// Folgas (esquerda, direita) de cada célula da coluna.
fn alinhar(v: &[(f32, f32)]) -> Alinhamento {
    if v.len() < 2 {
        return Alinhamento::Padrao;
    }
    let varia = |f: &dyn Fn(&(f32, f32)) -> f32| {
        let (a, b) = v.iter().map(f).fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
        b - a
    };
    let (e, d, m) = (varia(&|x| x.0), varia(&|x| x.1), varia(&|x| x.0 - x.1));
    if e < 1.5 {
        Alinhamento::Padrao
    } else if d < 1.5 {
        Alinhamento::Direita
    } else if m < 3.0 {
        Alinhamento::Centro
    } else {
        Alinhamento::Padrao
    }
}

fn texto_celula(letras: Vec<Letra>) -> Vec<Trecho> {
    let mut r = vec![];
    for f in fragmentos(letras) {
        if !r.is_empty() {
            r.push(Trecho::novo(" "));
        }
        r.extend(trechos(&f, false));
    }
    limpar(compactar(r))
}

/// Tabela sem bordas: 3 ou mais linhas seguidas com pedaços alinhados em colunas.
fn tabelas_sem_linhas(frags: &mut Vec<Frag>, largura: f32) -> Vec<Grade> {
    let mut linhas: Vec<Vec<usize>> = vec![];
    for (i, f) in frags.iter().enumerate() {
        match linhas.last_mut() {
            Some(l) if (frags[l[0]].base - f.base).abs() < 0.4 * f.tam => l.push(i),
            _ => linhas.push(vec![i]),
        }
    }
    let mut usados: HashSet<usize> = HashSet::new();
    let mut saida = vec![];
    let mut i = 0;
    while i < linhas.len() {
        let mut j = i;
        while j < linhas.len() {
            let f = &frags[linhas[j][0]];
            let d = if j == i { 0.0 } else { frags[linhas[j - 1][0]].base - f.base };
            // Linha com um pedaço só vale se for continuação de uma célula que não a primeira.
            let continua = j > i
                && d < 1.45 * f.tam
                && linhas[i..j].iter().filter(|l| l.len() >= 2).all(|l| f.x0 > frags[l[0]].x1)
                && linhas[i..j].iter().flatten().any(|k| frags[*k].x0 < f.x1 && frags[*k].x1 > f.x0);
            if d > 3.0 * f.tam || (linhas[j].len() < 2 && !continua) {
                break;
            }
            j += 1;
        }
        if linhas[i..j].iter().filter(|l| l.len() >= 2).count() >= 3 {
            if let Some(g) = grade_alinhada(frags, &linhas[i..j], largura) {
                usados.extend(linhas[i..j].iter().flatten());
                saida.push(g);
            }
        }
        i = j.max(i + 1);
    }
    let mut n = 0;
    frags.retain(|_| {
        n += 1;
        !usados.contains(&(n - 1))
    });
    saida
}

fn grade_alinhada(frags: &[Frag], linhas: &[Vec<usize>], largura: f32) -> Option<Grade> {
    // Colunas = faixas horizontais ocupadas, sem sobreposição entre si.
    let mut faixas: Vec<(f32, f32)> = linhas.iter().flatten().map(|i| (frags[*i].x0, frags[*i].x1)).collect();
    faixas.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut col: Vec<(f32, f32)> = vec![];
    for f in faixas {
        match col.last_mut() {
            Some(c) if f.0 < c.1 + 2.0 => c.1 = c.1.max(f.1),
            _ => col.push(f),
        }
    }
    let n = col.len();
    if n < 2 || linhas.iter().any(|l| l.len() > n) {
        return None;
    }
    let cheias: usize = linhas.iter().map(Vec::len).sum();
    let completas = linhas.iter().filter(|l| l.len() >= 2);
    if completas.clone().map(Vec::len).sum::<usize>() * 10 < n * completas.count() * 6 {
        return None;
    }
    // Duas ou três colunas largas de texto corrido não são tabela.
    let media = linhas.iter().flatten().map(|i| frags[*i].x1 - frags[*i].x0).sum::<f32>() / cheias as f32;
    if n <= 3 && media > largura * 0.75 / n as f32 * 0.75 {
        return None;
    }
    let coluna = |f: &Frag| col.iter().position(|c| f.x0 >= c.0 - 0.1 && f.x0 <= c.1).unwrap_or(0);
    let mut folgas: Vec<Vec<(f32, f32)>> = vec![vec![]; n];
    let mut corpo: Vec<Vec<Vec<Trecho>>> = vec![];
    for l in linhas {
        if let ([i], Some(ultima)) = (&l[..], corpo.last_mut()) {
            let f = &frags[*i];
            let c = &mut ultima[coluna(f)];
            if !c.is_empty() {
                c.push(Trecho::novo(" "));
            }
            c.extend(trechos(f, false));
            continue;
        }
        let mut r = vec![vec![]; n];
        for i in l {
            let f = &frags[*i];
            let c = coluna(f);
            folgas[c].push((f.x0 - col[c].0, col[c].1 - f.x1));
            r[c].extend(trechos(f, false));
        }
        corpo.push(r);
    }
    let todos = || linhas.iter().flatten().map(|i| &frags[*i]);
    let caixa = Caixa {
        x0: col[0].0,
        x1: col[n - 1].1,
        y0: todos().map(|f| f.base - 0.2 * f.tam).fold(f32::MAX, f32::min),
        y1: todos().map(|f| f.base + 0.8 * f.tam).fold(f32::MIN, f32::max),
    };
    Some(Grade { caixa, linhas: corpo, alinhamentos: folgas.iter().map(|f| alinhar(f)).collect() })
}

// ---------------------------------------------------------------- blocos

/// Linha de sumário: título, pontinhos e número da página.
fn sumario(t: &str) -> bool {
    t.contains("......")
}

fn trechos(f: &Frag, titulo: bool) -> Vec<Trecho> {
    let mono = f.todas(|l| l.mono);
    // Espaço não tem estilo próprio: segue a letra anterior.
    let mut letras = f.letras.clone();
    for i in 1..letras.len() {
        if letras[i].c.is_whitespace() {
            let a = letras[i - 1].clone();
            letras[i] = Letra { c: letras[i].c, tam: letras[i].tam, base: letras[i].base, ..a };
        }
    }
    let r = letras
        .iter()
        .map(|l| Trecho {
            texto: match l.c {
                '\u{2}' | '\u{AD}' => "\u{AD}".into(),
                '\u{A0}' => " ".into(),
                // Número pequeno e elevado: nota de rodapé ou potência (m²).
                c @ '0'..='9' if l.tam < 0.85 * f.tam && l.base > f.base + 0.1 * f.tam => {
                    "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().nth(c as usize - '0' as usize).unwrap_or(c).to_string()
                }
                c => c.to_string(),
            },
            negrito: l.negrito && !titulo,
            italico: l.italico,
            codigo: l.mono && !mono,
            link: l.link.as_ref().map(|u| u.to_string()),
            ..Default::default()
        })
        .collect();
    limpar(compactar(r))
}

/// Tira espaços das pontas e espaços repetidos.
fn limpar(mut t: Vec<Trecho>) -> Vec<Trecho> {
    let mut espaco = true;
    for x in &mut t {
        x.texto = x
            .texto
            .chars()
            .filter(|c| {
                let e = *c == ' ';
                let fica = !(e && espaco);
                espaco = e;
                fica
            })
            .collect();
    }
    for x in t.iter_mut().filter(|x| sumario(&x.texto)) {
        let (a, b) = (x.texto.find("....").unwrap_or(0), x.texto.rfind("....").unwrap_or(0) + 4);
        x.texto = format!("{} … {}", x.texto[..a].trim_end(), x.texto[b..].trim_start_matches(['.', ' ']));
    }
    while let Some(u) = t.last_mut() {
        u.texto.truncate(u.texto.trim_end().len());
        if !u.texto.is_empty() {
            break;
        }
        t.pop();
    }
    t.retain(|x| !x.texto.is_empty());
    t
}

/// Remove `n` caracteres do começo (o marcador da lista).
fn cortar_inicio(t: Vec<Trecho>, mut n: usize) -> Vec<Trecho> {
    let mut r = vec![];
    for mut x in t {
        let k = x.texto.chars().count().min(n);
        x.texto = x.texto.chars().skip(k).collect();
        n -= k;
        r.push(x);
    }
    limpar(r)
}

struct Para {
    linhas: Vec<Linha>,
    nivel: Option<u8>,
    codigo: bool,
}

fn montar_blocos(itens: Vec<Item>, corpo: f32) -> Vec<Bloco> {
    // Tamanhos maiores que o do texto comum viram níveis de título.
    let mut tamanhos: Vec<i32> = itens
        .iter()
        .filter_map(|i| match i {
            Item::Linha(l) => {
                let forte = l.f.todas(|c| c.negrito);
                if sumario(&l.f.texto()) {
                    return None;
                }
                let maior = l.f.tam >= corpo * 1.12 || (forte && l.f.tam >= corpo * 1.04);
                (maior && l.f.texto().chars().any(char::is_alphabetic)).then(|| chave(l.f.tam))
            }
            _ => None,
        })
        .collect();
    tamanhos.sort_by(|a, b| b.cmp(a));
    tamanhos.dedup();

    // Distância usual entre linhas do mesmo parágrafo, por tamanho de letra.
    let mut dist: HashMap<i32, BTreeMap<i32, usize>> = HashMap::new();
    for w in itens.windows(2) {
        if let [Item::Linha(a), Item::Linha(b)] = w {
            let d = a.f.base - b.f.base;
            if a.pagina == b.pagina && chave(a.f.tam) == chave(b.f.tam) && d > 0.0 && d < 2.2 * a.f.tam && b.marcador.is_none() {
                *dist.entry(chave(a.f.tam)).or_default().entry((d * 2.0).round() as i32).or_default() += 1;
            }
        }
    }
    let entrelinha = |t: f32| {
        dist.get(&chave(t))
            .and_then(|m| m.iter().max_by_key(|x| (x.1, -x.0)).map(|x| *x.0 as f32 / 2.0))
            .unwrap_or(1.25 * t)
    };

    enum Parte {
        P(Para),
        B(Bloco),
    }
    let mut partes: Vec<Parte> = vec![];
    for i in itens {
        let l = match i {
            Item::Tabela(t) => {
                partes.push(Parte::B(Bloco::Tabela { linhas: t.linhas, alinhamentos: t.alinhamentos }));
                continue;
            }
            Item::Imagem(i) => {
                partes.push(Parte::B(Bloco::Paragrafo(vec![Trecho { imagem: Some(i), ..Default::default() }])));
                continue;
            }
            Item::Linha(l) => l,
        };
        let codigo = l.f.todas(|c| c.mono);
        let nivel = tamanhos.iter().position(|t| *t == chave(l.f.tam)).filter(|_| !codigo && !sumario(&l.f.texto())).map(|p| (p + 1).min(6) as u8);
        if let Some(Parte::P(p)) = partes.last_mut() {
            let u = p.linhas.last().unwrap();
            let d = u.f.base - l.f.base;
            let e = entrelinha(l.f.tam);
            let mesma_pagina = u.pagina == l.pagina && d > 0.0;
            let junta = if p.codigo != codigo || p.nivel != nivel {
                false
            } else if codigo {
                mesma_pagina && d < 2.6 * l.f.tam
            } else if (l.marcador.is_some() && nivel.is_none()) || numero_de_secao(&l.f.texto()).is_some() || sumario(&u.f.texto()) {
                false
            } else if mesma_pagina {
                // Se a primeira palavra desta linha caberia na anterior, a quebra foi proposital.
                let palavra = l.f.texto().split(' ').next().map_or(0, |p| p.chars().count()) as f32 * 0.5 * l.f.tam;
                let coube = u.f.x1 + palavra + 0.8 * l.f.tam < u.direita;
                let recuo = l.f.x0 - u.f.x0 > 0.8 * l.f.tam && p.linhas.len() > 1 && p.linhas[0].marcador.is_none();
                let mesmo_peso = nivel.is_some() || u.f.todas(|c| c.negrito) == l.f.todas(|c| c.negrito) || !coube;
                d < 1.3 * e && !coube && !recuo && mesmo_peso
            } else {
                // Continuação na página ou coluna seguinte.
                let t = u.f.texto();
                nivel.is_none()
                    && !t.ends_with(['.', '!', '?', ':', ';'])
                    && l.f.texto().chars().next().is_some_and(char::is_lowercase)
            };
            if junta {
                p.linhas.push(l);
                continue;
            }
        }
        partes.push(Parte::P(Para { linhas: vec![l], nivel, codigo }));
    }

    let mut r: Vec<Bloco> = vec![];
    // Lista em construção: (recuo, ordenada, número, texto)
    let mut lista: Vec<(f32, bool, usize, Vec<Bloco>)> = vec![];
    for p in partes {
        let p = match p {
            Parte::B(b) => {
                fechar_lista(&mut lista, &mut r);
                r.push(b);
                continue;
            }
            Parte::P(p) => p,
        };
        if p.codigo {
            fechar_lista(&mut lista, &mut r);
            r.push(Bloco::Codigo(texto_codigo(&p.linhas)));
            continue;
        }
        let texto = juntar(&p.linhas, p.nivel.is_some());
        if texto.is_empty() {
            continue;
        }
        if let Some(n) = p.nivel {
            fechar_lista(&mut lista, &mut r);
            r.push(if texto_puro(&texto).chars().count() < 220 { Bloco::Titulo(n, texto) } else { Bloco::Paragrafo(texto) });
            continue;
        }
        match &p.linhas[0].marcador {
            Some(m) => {
                let puro = texto_puro(&texto);
                let corte = marcador_de(&puro).map_or(0, |x| puro.chars().count() - x.2.chars().count());
                let corpo = vec![Bloco::Paragrafo(cortar_inicio(texto, corte))];
                lista.push((m.x, m.ordenada, m.numero, corpo));
            }
            None => {
                fechar_lista(&mut lista, &mut r);
                r.push(Bloco::Paragrafo(texto));
            }
        }
    }
    fechar_lista(&mut lista, &mut r);
    r
}

fn fechar_lista(itens: &mut Vec<(f32, bool, usize, Vec<Bloco>)>, r: &mut Vec<Bloco>) {
    let v = std::mem::take(itens);
    let mut i = 0;
    while i < v.len() {
        let (l, prox) = aninhar(&v, i);
        r.push(Bloco::Lista(l));
        i = prox;
    }
}

/// Monta a lista que começa em `i`; itens mais recuados viram sublistas.
fn aninhar(v: &[(f32, bool, usize, Vec<Bloco>)], mut i: usize) -> (Lista, usize) {
    let (x, ordenada, inicio) = (v[i].0, v[i].1, v[i].2);
    let mut l = Lista { ordenada, inicio, itens: vec![] };
    while i < v.len() {
        if v[i].0 > x + 6.0 && !l.itens.is_empty() {
            let (sub, prox) = aninhar(v, i);
            l.itens.last_mut().unwrap().push(Bloco::Lista(sub));
            i = prox;
        } else if v[i].0 < x - 6.0 || v[i].1 != ordenada || (ordenada && !l.itens.is_empty() && v[i].2 != inicio + l.itens.len()) {
            break;
        } else {
            l.itens.push(v[i].3.clone());
            i += 1;
        }
    }
    (l, i)
}

fn juntar(linhas: &[Linha], titulo: bool) -> Vec<Trecho> {
    let mut r: Vec<Trecho> = vec![];
    for l in linhas {
        let t = trechos(&l.f, titulo);
        if let Some(u) = r.last_mut() {
            let minuscula = t.first().and_then(|x| x.texto.chars().next()).is_some_and(char::is_lowercase);
            let antes = u.texto.chars().rev().nth(1).is_some_and(char::is_alphabetic);
            if u.texto.ends_with('\u{AD}') || (u.texto.ends_with('-') && antes && minuscula) {
                u.texto.pop(); // palavra partida no fim da linha
            } else {
                r.push(Trecho { texto: " ".into(), ..mesmo(r.last().unwrap(), t.first()) });
            }
        }
        r.extend(t);
    }
    let mut r = compactar(r);
    r.iter_mut().for_each(|x| x.texto = x.texto.replace('\u{AD}', ""));
    limpar(compactar(r))
}

/// O espaço entre linhas herda o estilo só se for igual dos dois lados.
fn mesmo(a: &Trecho, b: Option<&Trecho>) -> Trecho {
    match b {
        Some(b) if a.mesmo_estilo(b) => a.clone(),
        _ => Trecho::default(),
    }
}

fn texto_codigo(linhas: &[Linha]) -> String {
    let x = linhas.iter().map(|l| l.f.x0).fold(f32::MAX, f32::min);
    let mut r = String::new();
    for (i, l) in linhas.iter().enumerate() {
        let largura = l.f.letras.iter().filter(|c| !c.c.is_whitespace()).map(|c| c.x1 - c.x0).fold(0.0, f32::max).max(1.0);
        if i > 0 {
            r.push('\n');
        }
        r.push_str(&" ".repeat(((l.f.x0 - x) / largura).round() as usize));
        r.push_str(&l.f.texto());
    }
    r
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn reconhece_marcadores() {
        assert_eq!(marcador_de("• maçã"), Some((false, 1, "maçã")));
        assert_eq!(marcador_de("12. décimo"), Some((true, 12, "décimo")));
        assert_eq!(marcador_de("b) segundo"), Some((true, 2, "segundo")));
        assert_eq!(marcador_de("3.14 é pi"), None);
        assert_eq!(marcador_de("2024 foi"), None);
        assert_eq!(marcador_de("-5 graus"), None);
        assert_eq!(numero_de_secao("3.1. Método"), Some(4));
        assert_eq!(numero_de_secao("2.4"), Some(3));
        assert_eq!(numero_de_secao("1.250 unidades"), None);
        assert_eq!(texto_puro(&limpar(vec![Trecho::novo("1. Início ........... 2")])), "1. Início … 2");
    }

    #[test]
    fn aninha_por_recuo() {
        let p = |t: &str| vec![Bloco::Paragrafo(vec![Trecho::novo(t)])];
        let v = vec![(10.0, false, 1, p("a")), (30.0, false, 1, p("b")), (10.0, false, 1, p("c"))];
        let (l, n) = aninhar(&v, 0);
        assert_eq!((n, l.itens.len(), l.itens[0].len()), (3, 2, 2));
    }
}
