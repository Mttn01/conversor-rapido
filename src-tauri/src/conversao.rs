//! Regras gerais: que formatos existem, qual caminho cada conversão segue e como o resultado é salvo.

use crate::{docx_saida, html, imagens, impressao, md_entrada, md_saida, motor, pdf_entrada, planilhas, word};
use regex::{Captures, Regex};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use tauri::AppHandle;

pub const EXTENSOES: &[&str] = &["docx", "pdf", "md", "markdown", "html", "htm", "xlsx", "csv", "jpg", "jpeg", "jfif", "png", "webp"];
pub const ACEITOS: &str = "Word (.docx), PDF, Markdown (.md), HTML, Excel (.xlsx), CSV, JPG, PNG e WebP";
const LIMITE: u64 = 500 * 1024 * 1024;

/// Tipo do arquivo pela extensão, com os nomes equivalentes unificados.
pub fn extensao(p: &Path) -> String {
    let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match e.as_str() {
        "markdown" => "md".into(),
        "htm" => "html".into(),
        "jpeg" | "jfif" => "jpg".into(),
        _ => e,
    }
}

/// Formatos de saída (id, nome na tela) possíveis para cada tipo de entrada.
pub fn saidas(ext: &str) -> &'static [(&'static str, &'static str)] {
    match ext {
        "md" => &[("pdf", "PDF"), ("docx", "Word")],
        "docx" => &[("pdf", "PDF"), ("md", "Markdown")],
        "pdf" => &[("docx", "Word"), ("md", "Markdown"), ("jpg", "JPG"), ("png", "PNG")],
        "html" => &[("pdf", "PDF"), ("md", "Markdown")],
        "xlsx" => &[("csv", "CSV")],
        "csv" => &[("xlsx", "Excel")],
        "jpg" => &[("png", "PNG"), ("webp", "WebP"), ("pdf", "PDF")],
        "png" => &[("jpg", "JPG"), ("webp", "WebP"), ("pdf", "PDF")],
        "webp" => &[("jpg", "JPG"), ("png", "PNG"), ("pdf", "PDF")],
        _ => &[],
    }
}

pub fn recusa(ext: &str) -> String {
    match ext {
        "doc" => "Este é o formato antigo do Word (.doc). Abra no Word e salve como .docx.".into(),
        "xls" => "Este é o formato antigo do Excel (.xls). Abra no Excel e salve como .xlsx.".into(),
        "" => format!("Arquivo sem extensão. O programa aceita {ACEITOS}."),
        e => format!("Arquivos .{e} ainda não são aceitos. O programa aceita {ACEITOS}."),
    }
}

#[derive(Default)]
struct Resultado {
    bytes: Vec<u8>,
    /// Imagens de um Markdown, salvas em uma pasta ao lado.
    imagens: Vec<(String, Vec<u8>)>,
    avisos: Vec<String>,
}

pub struct Feito {
    /// Arquivo criado, ou a pasta quando são vários.
    pub arquivo: PathBuf,
    pub avisos: Vec<String>,
}

pub fn converter(app: &AppHandle, dll: &Path, entrada: &Path, saida: &str, andamento: &dyn Fn(f32, &str)) -> Result<Feito, String> {
    let ext = extensao(entrada);
    if !saidas(&ext).iter().any(|s| s.0 == saida) {
        return Err(recusa(&ext));
    }
    andamento(0.05, "Lendo o arquivo");
    let bytes = ler(entrada)?;
    let pasta = entrada.parent().unwrap_or(Path::new("."));
    let titulo = entrada.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let r = match (ext.as_str(), saida) {
        ("md", "pdf") => {
            let html = md_entrada::para_html(&md_entrada::decodificar(&bytes))?;
            let (html, imagens, avisos) = trazer_imagens(&html, pasta);
            andamento(0.4, "Montando as páginas");
            let t = impressao::Trabalho { html: impressao::pagina(&titulo, &html), imagens, ..Default::default() };
            Resultado { bytes: impressao::imprimir(app, t)?, avisos, ..Default::default() }
        }
        ("md", "docx") => {
            let (blocos, avisos) = md_entrada::para_modelo(&md_entrada::decodificar(&bytes), pasta);
            andamento(0.5, "Montando o documento");
            Resultado { bytes: docx_saida::gravar(&blocos)?, avisos, ..Default::default() }
        }
        ("docx", "pdf") => {
            conferir_docx(&bytes)?;
            docx_para_pdf(app, &titulo, bytes, andamento)?
        }
        ("docx", "md") => {
            conferir_docx(&bytes)?;
            andamento(0.3, "Lendo o documento");
            let r = motor::ler(app, bytes, "estrutura")?;
            andamento(0.8, "Escrevendo o Markdown");
            let (html, imagens) = separar_imagens(&r.html);
            Resultado { bytes: html_para_md(&html)?.into_bytes(), imagens, avisos: r.avisos }
        }
        ("html", _) => {
            let r = motor::ler(app, html::texto(&bytes).into_bytes(), if saida == "pdf" { "pagina" } else { "html" })?;
            andamento(0.5, "Montando o documento");
            let mut avisos = r.avisos;
            let vazia = "Esta página não tem conteúdo para converter. Ela pode depender de JavaScript ou da internet.";
            if r.html.trim().is_empty() {
                return Err(vazia.into());
            }
            if saida == "pdf" {
                let (h, sem_estilo) = html::embutir(&r.html, pasta);
                let (h, imagens, faltas) = trazer_imagens(&h, pasta);
                avisos.extend(sem_estilo.into_iter().chain(faltas));
                Resultado { bytes: impressao::imprimir(app, impressao::Trabalho { html: h, imagens, ..Default::default() })?, avisos, ..Default::default() }
            } else {
                let (h, imagens) = separar_imagens(&r.html);
                let md = html_para_md(&h)?;
                if md.trim().is_empty() {
                    return Err(vazia.into());
                }
                Resultado { bytes: md.into_bytes(), imagens, avisos }
            }
        }
        ("xlsx", _) => {
            let (mut abas, avisos) = planilhas::para_csv(bytes, &planilhas::regional(), &|p| andamento(0.1 + 0.8 * p, "Lendo as abas"))?;
            if abas.len() > 1 {
                let mut p = Pasta::criar(pasta, &format!("{titulo}_abas"))?;
                for a in abas {
                    p.gravar(&nome_de_arquivo(&a.nome), "csv", a.csv)?;
                }
                return Ok(p.pronta(avisos));
            }
            Resultado { bytes: abas.remove(0).csv, avisos, ..Default::default() }
        }
        ("csv", _) => {
            andamento(0.3, "Montando a planilha");
            let (bytes, avisos) = planilhas::para_xlsx(&md_entrada::decodificar(&bytes), &titulo)?;
            Resultado { bytes, avisos, ..Default::default() }
        }
        ("jpg" | "png" | "webp", "pdf") => {
            let mut a = imagens::Album::novo();
            let animada = a.incluir(&bytes)?;
            let avisos = animada.then(|| AVISO_ANIMADA.to_string()).into_iter().collect();
            Resultado { bytes: a.fechar(&titulo), avisos, ..Default::default() }
        }
        ("jpg" | "png" | "webp", _) => {
            andamento(0.3, "Convertendo a imagem");
            let (bytes, avisos) = imagens::converter(&bytes, saida)?;
            Resultado { bytes, avisos, ..Default::default() }
        }
        ("pdf", "jpg" | "png") => {
            let (mut unica, mut varias) = (None, None);
            imagens::paginas(dll, &bytes, saida, &mut |n, total, b| {
                if total == 1 {
                    unica = Some(b);
                    return Ok(());
                }
                if varias.is_none() {
                    varias = Some(Pasta::criar(pasta, &format!("{titulo}_paginas"))?);
                }
                let casas = total.to_string().len().max(2);
                varias.as_mut().unwrap().gravar(&format!("{titulo}-{n:0casas$}"), saida, b)?;
                andamento(0.05 + 0.9 * n as f32 / total as f32, &format!("Página {n} de {total}"));
                Ok(())
            })?;
            if let Some(p) = varias {
                return Ok(p.pronta(vec![]));
            }
            Resultado { bytes: unica.unwrap_or_default(), ..Default::default() }
        }
        ("pdf", _) => {
            let l = pdf_entrada::ler(dll, &bytes, &|p| andamento(0.05 + 0.85 * p, "Lendo as páginas"))?;
            andamento(0.92, "Montando o documento");
            if saida == "docx" {
                Resultado { bytes: docx_saida::gravar(&l.blocos)?, avisos: l.avisos, ..Default::default() }
            } else {
                let s = md_saida::gravar(&l.blocos);
                Resultado { bytes: s.texto.into_bytes(), imagens: s.imagens, avisos: l.avisos }
            }
        }
        _ => return Err(recusa(&ext)),
    };
    andamento(0.97, "Salvando");
    salvar(pasta, &titulo, saida, r)
}

const AVISO_ANIMADA: &str = "Este WebP é animado: só o primeiro quadro foi convertido.";

/// Várias imagens em um só PDF. Uma imagem com defeito fica de fora e as outras continuam.
/// Devolve o resultado e, para cada arquivo que falhou, a posição e o motivo.
pub fn juntar(entradas: &[PathBuf], andamento: &dyn Fn(usize)) -> Result<(Feito, Vec<(usize, String)>), String> {
    let (mut album, mut falhas, mut primeira, mut boas, mut avisos) = (imagens::Album::novo(), vec![], None, 0, vec![]);
    for (i, p) in entradas.iter().enumerate() {
        andamento(i);
        match ler(p).and_then(|b| album.incluir(&b)) {
            Ok(animada) => {
                if animada {
                    avisos.push(format!("{}: {AVISO_ANIMADA}", p.file_name().unwrap_or_default().to_string_lossy()));
                }
                primeira.get_or_insert(p);
                boas += 1;
            }
            Err(e) => falhas.push((i, e)),
        }
    }
    let Some(p) = primeira else { return Err("Nenhuma das imagens pôde ser lida.".into()) };
    let nome = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let nome = if boas > 1 { format!("{nome} e mais {}", boas - 1) } else { nome };
    let r = Resultado { bytes: album.fechar(&nome), avisos, ..Default::default() };
    Ok((salvar(p.parent().unwrap_or(Path::new(".")), &nome, "pdf", r)?, falhas))
}

fn docx_para_pdf(app: &AppHandle, titulo: &str, bytes: Vec<u8>, andamento: &dyn Fn(f32, &str)) -> Result<Resultado, String> {
    let mut avisos = vec![];
    if word::instalado() {
        andamento(0.2, "Convertendo com o Microsoft Word");
        match word::para_pdf(&bytes) {
            Ok(b) => return Ok(Resultado { bytes: b, ..Default::default() }),
            Err(e) => avisos.push(format!("O Microsoft Word falhou ({e}); foi usado o conversor interno. O visual pode mudar.")),
        }
    } else {
        avisos.push("Convertido sem o Microsoft Word: confira o resultado, pois o visual pode mudar.".into());
    }
    andamento(0.3, "Lendo o documento");
    let r = motor::ler(app, bytes, "visual")?;
    andamento(0.6, "Montando as páginas");
    let titulo = titulo.replace('&', "&amp;").replace('<', "&lt;");
    let html = format!("<!doctype html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\"><title>{titulo}</title></head><body>{}</body></html>", r.html);
    avisos.extend(r.avisos);
    let t = impressao::Trabalho { html, cabecalho: r.cabecalho, rodape: r.rodape, ..Default::default() };
    Ok(Resultado { bytes: impressao::imprimir(app, t)?, avisos, ..Default::default() })
}

fn ler(p: &Path) -> Result<Vec<u8>, String> {
    let erro = |e: std::io::Error| match e.kind() {
        ErrorKind::NotFound => "O arquivo não está mais nesse lugar. Ele foi movido, renomeado ou apagado?".to_string(),
        ErrorKind::PermissionDenied => "O Windows não deixou ler este arquivo. Ele pode estar aberto em outro programa.".into(),
        _ if e.raw_os_error() == Some(32) => "Este arquivo está aberto em outro programa. Feche-o e tente de novo.".into(),
        _ => format!("Não foi possível ler o arquivo ({e})."),
    };
    let m = std::fs::metadata(p).map_err(erro)?;
    if m.len() == 0 {
        return Err("Este arquivo está vazio.".into());
    }
    if m.len() > LIMITE {
        return Err("Este arquivo passa de 500 MB, o limite do programa.".into());
    }
    std::fs::read(p).map_err(erro)
}

fn conferir_docx(b: &[u8]) -> Result<(), String> {
    if b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err("Este arquivo do Word está protegido por senha ou no formato antigo (.doc). Salve uma cópia .docx sem senha.".into());
    }
    let z = zip::ZipArchive::new(std::io::Cursor::new(b)).map_err(|_| "Este arquivo está danificado ou não é um Word de verdade.")?;
    if z.index_for_name("word/document.xml").is_none() && !z.file_names().any(|n| n.starts_with("word/document")) {
        return Err("Este arquivo está danificado ou não é um Word de verdade.".into());
    }
    Ok(())
}

fn html_para_md(html: &str) -> Result<String, String> {
    use htmd::options::*;
    let o = Options {
        bullet_list_marker: BulletListMarker::Dash,
        ul_bullet_spacing: 1,
        ol_number_spacing: 1,
        hr_style: HrStyle::Dashes,
        ..Default::default()
    };
    let md = htmd::HtmlToMarkdown::builder()
        .options(o)
        .skip_tags(vec!["script", "style"])
        .add_handler(vec!["del", "s", "strike"], |h: &dyn htmd::element_handler::Handlers, e: &htmd::element_handler::Element| {
            let t = h.walk_children_content(e.node, e.context);
            Some(if t.trim().is_empty() { t } else { format!("~~{}~~", t.trim()) }.into())
        })
        .build()
        .convert(html)
        .map_err(|_| "Não foi possível escrever o Markdown.")?;
    // Marcas postas por motor.ts, que o htmd protegeria com barras se fossem colchetes.
    let md = md.replace('\u{E003}', "[^").replace('\u{E004}', "]").replace('\u{E005}', "[x] ").replace('\u{E006}', "[ ] ");
    Ok(md.replace("\\$", "$").trim().to_string() + "\n")
}

/// Tag <img> inteira, respeitando ">" dentro de aspas.
fn tags_img() -> Regex {
    Regex::new(r#"(?is)<img\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap()
}

fn fontes() -> Regex {
    Regex::new(r#"(?is)(<img\b[^>]*?\ssrc\s*=\s*)(?:"([^"]*)"|'([^']*)')"#).unwrap()
}

/// Lê as imagens locais citadas no HTML e troca o endereço pelo da página de impressão.
fn trazer_imagens(html: &str, pasta: &Path) -> (String, Vec<Vec<u8>>, Vec<String>) {
    let (mut imagens, mut avisos) = (vec![], vec![]);
    let (fontes, alt) = (fontes(), Regex::new(r#"(?is)\salt\s*=\s*"([^"]*)""#).unwrap());
    let html = tags_img().replace_all(html, |t: &Captures| {
        let Some(c) = fontes.captures(&t[0]) else { return String::new() };
        let url = c.get(2).or(c.get(3)).map_or("", |m| m.as_str()).replace("&amp;", "&");
        match md_entrada::bytes_da_imagem(&url, pasta) {
            Ok(b) => {
                imagens.push(b);
                fontes.replace(&t[0], format!("${{1}}\"img/{}\"", imagens.len() - 1)).into_owned()
            }
            Err(e) => {
                avisos.push(e);
                format!("[imagem: {}]", alt.captures(&t[0]).map_or("", |c| c.get(1).unwrap().as_str()))
            }
        }
    });
    (html.into_owned(), imagens, avisos)
}

/// Tira do HTML as imagens embutidas, que no Markdown viram arquivos.
fn separar_imagens(html: &str) -> (String, Vec<(String, Vec<u8>)>) {
    let mut imagens: Vec<(String, Vec<u8>)> = vec![];
    let html = fontes().replace_all(html, |c: &Captures| {
        let url = c.get(2).or(c.get(3)).map_or("", |m| m.as_str());
        if !url.starts_with("data:") {
            return c[0].to_string(); // imagem que já é um arquivo continua onde está
        }
        let bytes = md_entrada::bytes_da_imagem(url, Path::new(".")).ok();
        let Some(img) = bytes.and_then(|b| crate::modelo::preparar_imagem(b, "")) else { return c[0].to_string() };
        let nome = format!("imagem-{}.{}", imagens.len() + 1, img.ext);
        imagens.push((nome.clone(), img.bytes));
        format!("{}\"{}/{nome}\"", &c[1], md_saida::PASTA)
    });
    (html.into_owned(), imagens)
}

fn nome_livre(base: &str, n: usize) -> String {
    if n == 0 { base.to_string() } else { format!("{base} ({n})") }
}

fn erro_ao_salvar(e: std::io::Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => "O Windows não deixou salvar nesta pasta. Copie o arquivo para Documentos e tente de novo.".into(),
        ErrorKind::StorageFull => "Não há espaço livre no disco para salvar o resultado.".into(),
        _ => format!("Não foi possível salvar o resultado ({e})."),
    }
}

/// Tira o que o Windows não aceita em nomes de arquivo.
fn nome_de_arquivo(t: &str) -> String {
    let t: String = t.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let t = t.trim().trim_end_matches('.');
    let raiz = t.split('.').next().unwrap_or("").to_uppercase();
    let reservado = matches!(raiz.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (raiz.len() == 4 && (raiz.starts_with("COM") || raiz.starts_with("LPT")) && raiz.ends_with(|c: char| c.is_ascii_digit()));
    if t.is_empty() || reservado { format!("_{t}") } else { t.to_string() }
}

/// Cria uma pasta nova, sem nunca aproveitar uma que já existia.
fn pasta_nova(pasta: &Path, base: &str) -> Result<PathBuf, String> {
    let mut n = 0;
    loop {
        let p = pasta.join(nome_livre(base, n));
        match std::fs::create_dir(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(erro_ao_salvar(e)),
        }
    }
}

/// Pasta com vários resultados. Se a conversão falhar no meio, o que foi criado é retirado.
struct Pasta {
    caminho: PathBuf,
    criados: Vec<PathBuf>,
    completa: bool,
}

impl Pasta {
    fn criar(pasta: &Path, base: &str) -> Result<Self, String> {
        Ok(Self { caminho: pasta_nova(pasta, base)?, criados: vec![], completa: false })
    }

    fn gravar(&mut self, base: &str, ext: &str, bytes: Vec<u8>) -> Result<(), String> {
        let f = salvar(&self.caminho, base, ext, Resultado { bytes, ..Default::default() })?;
        self.criados.push(f.arquivo);
        Ok(())
    }

    fn pronta(mut self, avisos: Vec<String>) -> Feito {
        self.completa = true;
        Feito { arquivo: self.caminho.clone(), avisos }
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        if !self.completa {
            for f in &self.criados {
                let _ = std::fs::remove_file(f);
            }
            let _ = std::fs::remove_dir(&self.caminho);
        }
    }
}

/// Grava com `create_new`, que falha se o nome já existir: nada é sobrescrito.
fn salvar(pasta: &Path, base: &str, ext: &str, mut r: Resultado) -> Result<Feito, String> {
    let erro = erro_ao_salvar;
    if !r.imagens.is_empty() {
        let destino = pasta_nova(pasta, &format!("{base}_imagens"))?;
        let nome = destino.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for (arquivo, b) in &r.imagens {
            std::fs::write(destino.join(arquivo), b).map_err(erro)?;
        }
        let texto = String::from_utf8_lossy(&r.bytes).replace(md_saida::PASTA, &endereco(&nome));
        r.bytes = texto.into_bytes();
        r.avisos.push(format!("As imagens foram salvas na pasta \"{nome}\"."));
    }
    let mut n = 0;
    loop {
        let arquivo = pasta.join(format!("{}.{ext}", nome_livre(base, n)));
        match OpenOptions::new().write(true).create_new(true).open(&arquivo) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(&r.bytes) {
                    drop(f);
                    let _ = std::fs::remove_file(&arquivo);
                    return Err(erro(e));
                }
                return Ok(Feito { arquivo, avisos: r.avisos });
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(erro(e)),
        }
    }
}

/// Codifica só o que quebraria um link do Markdown; acentos ficam legíveis.
fn endereco(t: &str) -> String {
    t.chars()
        .map(|c| match c {
            ' ' => "%20".into(),
            '(' => "%28".into(),
            ')' => "%29".into(),
            '%' => "%25".into(),
            '#' => "%23".into(),
            '?' => "%3F".into(),
            '<' => "%3C".into(),
            '>' => "%3E".into(),
            c => c.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn nunca_sobrescreve() {
        let d = std::env::temp_dir().join(format!("conversor-teste-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.md"), "original").unwrap();
        let r = || Resultado { bytes: b"novo".to_vec(), ..Default::default() };
        let f1 = salvar(&d, "a", "md", r()).unwrap();
        let f2 = salvar(&d, "a", "md", r()).unwrap();
        assert_eq!(f1.arquivo.file_name().unwrap(), "a (1).md");
        assert_eq!(f2.arquivo.file_name().unwrap(), "a (2).md");
        assert_eq!(std::fs::read_to_string(d.join("a.md")).unwrap(), "original");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn imagem_da_internet_nao_e_buscada() {
        let (h, i, a) = trazer_imagens(r#"<img src="https://x.com/a.png">"#, Path::new("."));
        assert!(h == "[imagem: ]" && i.is_empty() && a.len() == 1);
    }

    #[test]
    fn nomes_de_abas_viram_nomes_de_arquivo() {
        assert_eq!(nome_de_arquivo("Março/2026 <a>"), "Março_2026 _a_");
        assert_eq!(nome_de_arquivo("con"), "_con");
        assert_eq!(nome_de_arquivo("fim. "), "fim");
    }

    #[test]
    fn docx_invalido_tem_explicacao() {
        assert!(conferir_docx(b"nada").unwrap_err().contains("danificado"));
        assert!(conferir_docx(&[0xD0, 0xCF, 0x11, 0xE0, 0]).unwrap_err().contains("senha"));
    }
}
