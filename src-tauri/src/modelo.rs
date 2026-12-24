//! Modelo de documento comum: MD e PDF são lidos para cá, Word e MD são gravados a partir daqui.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trecho {
    pub texto: String,
    pub negrito: bool,
    pub italico: bool,
    pub riscado: bool,
    pub codigo: bool,
    pub link: Option<String>,
    pub imagem: Option<Imagem>,
    pub nota: Option<Vec<Trecho>>,
}

impl Trecho {
    pub fn novo(texto: impl Into<String>) -> Self {
        Self { texto: texto.into(), ..Default::default() }
    }

    pub fn mesmo_estilo(&self, o: &Trecho) -> bool {
        self.negrito == o.negrito
            && self.italico == o.italico
            && self.riscado == o.riscado
            && self.codigo == o.codigo
            && self.link == o.link
            && self.imagem.is_none()
            && o.imagem.is_none()
            && self.nota.is_none()
            && o.nota.is_none()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Imagem {
    pub bytes: Vec<u8>,
    /// "png" ou "jpg"
    pub ext: &'static str,
    pub alt: String,
    /// Largura em pontos, quando a origem informa (PDF).
    pub largura_pt: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct Lista {
    pub ordenada: bool,
    pub inicio: usize,
    pub itens: Vec<Vec<Bloco>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alinhamento {
    Padrao,
    Centro,
    Direita,
}

#[derive(Clone, Debug)]
pub enum Bloco {
    Titulo(u8, Vec<Trecho>),
    Paragrafo(Vec<Trecho>),
    Lista(Lista),
    Tabela { linhas: Vec<Vec<Vec<Trecho>>>, alinhamentos: Vec<Alinhamento> },
    Codigo(String),
    Citacao(Vec<Bloco>),
    Regua,
}

pub fn texto_puro(t: &[Trecho]) -> String {
    t.iter().map(|x| x.texto.as_str()).collect()
}

/// Junta trechos vizinhos de mesmo estilo.
pub fn compactar(t: Vec<Trecho>) -> Vec<Trecho> {
    let mut r: Vec<Trecho> = Vec::new();
    for x in t {
        match r.last_mut() {
            Some(u) if u.mesmo_estilo(&x) => u.texto.push_str(&x.texto),
            _ => r.push(x),
        }
    }
    r
}

/// Garante PNG ou JPEG, os formatos que Word e leitores de MD abrem sem problema.
pub fn preparar_imagem(bytes: Vec<u8>, alt: &str) -> Option<Imagem> {
    let (bytes, ext) = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        (bytes, "png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        (bytes, "jpg")
    } else {
        let img = image::load_from_memory(&bytes).ok()?;
        let mut v = std::io::Cursor::new(Vec::new());
        img.write_to(&mut v, image::ImageFormat::Png).ok()?;
        (v.into_inner(), "png")
    };
    Some(Imagem { bytes, ext, alt: alt.to_string(), largura_pt: None })
}
