//! Páginas HTML. A limpeza é feita por src/motor.ts; aqui entram os estilos e as imagens
//! que estão no computador. Nada vem da internet.

use crate::md_entrada::{bytes_da_imagem, caminho_local, decodificar};
use base64::Engine;
use regex::{Captures, Regex};
use std::path::Path;

fn re(t: &str) -> Regex {
    Regex::new(t).unwrap()
}

pub fn texto(bytes: &[u8]) -> String {
    if encoding_rs::Encoding::for_bom(bytes).is_none() && std::str::from_utf8(bytes).is_err() {
        let inicio = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).into_owned();
        let c = re(r#"(?i)<meta[^>]*charset\s*=\s*["']?\s*([\w-]+)"#).captures(&inicio);
        if let Some(e) = c.and_then(|c| encoding_rs::Encoding::for_label(c[1].as_bytes())) {
            return e.decode(bytes).0.into_owned();
        }
    }
    decodificar(bytes)
}

fn embutida(url: &str, pasta: &Path) -> String {
    if url.starts_with("data:") {
        return url.to_string();
    }
    let Ok(b) = bytes_da_imagem(url, pasta) else { return "data:,".into() };
    let ext = url.split(['?', '#']).next().unwrap_or("").rsplit('.').next().unwrap_or("").to_lowercase();
    let tipo = match ext.as_str() {
        "woff2" | "woff" | "ttf" | "otf" => format!("font/{ext}"),
        "svg" => "image/svg+xml".into(),
        "jpg" => "image/jpeg".into(),
        e => format!("image/{e}"),
    };
    format!("data:{tipo};base64,{}", base64::engine::general_purpose::STANDARD.encode(b))
}

/// Lê um arquivo de estilo com o que ele chama por @import e url(...).
fn estilo(url: &str, pasta: &Path, nivel: u8, faltou: &mut usize) -> String {
    let lido = caminho_local(url, pasta).and_then(|p| Some((std::fs::read(&p).ok()?, p)));
    let Some((bytes, caminho)) = lido else {
        *faltou += 1;
        return String::new();
    };
    let aqui = caminho.parent().unwrap_or(pasta);
    let css = decodificar(&bytes);
    let css = re(r#"(?i)@import\s+(?:url\(\s*)?["']?([^"')\s;]+)["']?\s*\)?([^;]*);"#).replace_all(&css, |c: &Captures| {
        if nivel >= 4 {
            return String::new();
        }
        let dentro = estilo(&c[1], aqui, nivel + 1, faltou);
        match c[2].trim() {
            "" => dentro,
            midia => format!("@media {midia}{{{dentro}}}"),
        }
    });
    let urls = re(r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)"']*))\s*\)"#);
    let css = urls.replace_all(&css, |c: &Captures| {
        let url = c.get(1).or(c.get(2)).or(c.get(3)).map_or("", |m| m.as_str()).trim();
        if url.is_empty() || url.starts_with('#') { c[0].to_string() } else { format!("url(\"{}\")", embutida(url, aqui)) }
    });
    css.replace("</", "<\\/")
}

/// Troca as marcas deixadas por motor.ts pelo conteúdo dos arquivos locais.
pub fn embutir(html: &str, pasta: &Path) -> (String, Option<String>) {
    let mut faltou = 0;
    let html = re("\u{E012}([^\u{E013}]*)\u{E013}").replace_all(html, |c: &Captures| estilo(&c[1], pasta, 0, &mut faltou));
    let html = re("\u{E010}([^\u{E011}]*)\u{E011}").replace_all(&html, |c: &Captures| embutida(&c[1].replace("&amp;", "&"), pasta));
    let aviso = (faltou > 0).then(|| "Parte do estilo da página está na internet ou não foi encontrada. O visual pode mudar.".to_string());
    (html.into_owned(), aviso)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn respeita_a_codificacao_declarada() {
        assert_eq!(texto(b"<meta charset=\"iso-8859-1\">a\xE7\xE3o"), "<meta charset=\"iso-8859-1\">ação");
        assert_eq!(texto("ação".as_bytes()), "ação");
    }

    #[test]
    fn estilo_da_internet_fica_de_fora() {
        let (h, a) = embutir("<style>\u{E012}https://x.com/a.css\u{E013}</style>", Path::new("."));
        assert!(h == "<style></style>" && a.is_some());
    }
}
