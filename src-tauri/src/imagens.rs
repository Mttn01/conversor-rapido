//! JPG, PNG e WebP entre si, imagens para PDF e páginas de PDF para imagens.

use image::codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPDecoder};
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, TextStr};
use pdfium_render::prelude::{PdfRenderConfig, Pixels};
use std::io::Cursor;
use std::path::Path;

pub struct Foto {
    img: DynamicImage,
    icc: Option<Vec<u8>>,
    formato: ImageFormat,
    /// Giro pedido pela câmera, ainda não aplicado a `img`.
    giro: Orientation,
    cor_original: ExtendedColorType,
    animada: bool,
}

pub fn abrir(bytes: &[u8]) -> Result<Foto, String> {
    let ruim = |_| "Esta imagem está danificada ou não é JPG, PNG nem WebP de verdade.".to_string();
    let leitor = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| ruim(()))?;
    let formato = leitor.format().ok_or_else(|| ruim(()))?;
    let animada = formato == ImageFormat::WebP && WebPDecoder::new(Cursor::new(bytes)).is_ok_and(|d| d.has_animation());
    let mut d = leitor.into_decoder().map_err(|_| ruim(()))?;
    let giro = d.orientation().unwrap_or(Orientation::NoTransforms);
    let cor_original = d.original_color_type();
    let icc = d.icc_profile().ok().flatten();
    let img = DynamicImage::from_decoder(d).map_err(|e| match e {
        image::ImageError::Limits(_) => "Esta imagem é grande demais para o programa.".to_string(),
        _ => ruim(()),
    })?;
    // O perfil de cor só serve se for do mesmo tipo da imagem já aberta (RGB ou cinza).
    let espaco: &[u8] = if img.color().has_color() { b"RGB " } else { b"GRAY" };
    let icc = icc.filter(|p| p.get(16..20) == Some(espaco));
    Ok(Foto { img, icc, formato, giro, cor_original, animada })
}

fn transparente(i: &DynamicImage) -> bool {
    i.color().has_alpha() && i.to_rgba8().pixels().any(|p| p.0[3] < 255)
}

fn sobre_branco(i: &DynamicImage) -> DynamicImage {
    let mut r = i.to_rgba8();
    for p in r.pixels_mut() {
        let a = p.0[3] as u32;
        for k in 0..3 {
            p.0[k] = ((p.0[k] as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
        }
        p.0[3] = 255;
    }
    DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(r).to_rgb8())
}

fn jpeg(i: &DynamicImage, icc: Option<Vec<u8>>, qualidade: u8) -> Result<Vec<u8>, String> {
    let i = if i.color().has_color() { DynamicImage::ImageRgb8(i.to_rgb8()) } else { DynamicImage::ImageLuma8(i.to_luma8()) };
    let mut v = vec![];
    let mut e = JpegEncoder::new_with_quality(&mut v, qualidade);
    if let Some(p) = icc {
        let _ = e.set_icc_profile(p);
    }
    e.write_image(i.as_bytes(), i.width(), i.height(), i.color().into())
        .map_err(|_| "Esta imagem é grande demais para JPG (limite de 65.535 pontos por lado).".to_string())?;
    Ok(v)
}

/// Devolve o arquivo novo e os avisos.
pub fn converter(bytes: &[u8], saida: &str) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut f = abrir(bytes)?;
    f.img.apply_orientation(f.giro);
    let mut avisos = vec![];
    if f.animada {
        avisos.push("Este WebP é animado: só o primeiro quadro foi convertido.".to_string());
    }
    let v = match saida {
        "jpg" => {
            if transparente(&f.img) {
                f.img = sobre_branco(&f.img);
                avisos.push("JPG não tem transparência: o fundo ficou branco.".into());
            }
            jpeg(&f.img, f.icc, 92)?
        }
        "png" => {
            let mut v = vec![];
            let mut e = PngEncoder::new(&mut v);
            if let Some(p) = f.icc {
                let _ = e.set_icc_profile(p);
            }
            f.img.write_with_encoder(e).map_err(|_| "Não foi possível gravar o PNG.")?;
            v
        }
        _ => {
            let (l, a) = (f.img.width(), f.img.height());
            if l > 16383 || a > 16383 {
                return Err("Esta imagem é grande demais para WebP (limite de 16.383 pontos por lado).".into());
            }
            // PNG vira WebP sem perda; foto que já tinha perda usa qualidade alta.
            let sem_perda = f.formato == ImageFormat::Png;
            let alfa = f.img.color().has_alpha();
            let pontos = if alfa { f.img.to_rgba8().into_raw() } else { f.img.to_rgb8().into_raw() };
            let e = if alfa { webp::Encoder::from_rgba(&pontos, l, a) } else { webp::Encoder::from_rgb(&pontos, l, a) };
            let v = e.encode_simple(sem_perda, 90.0).map_err(|_| "Não foi possível gravar o WebP.")?.to_vec();
            match f.icc {
                // O perfil de tons de cinza não vale para o WebP, que é sempre RGB.
                Some(p) if f.img.color().has_color() => webp_com_perfil(&v, &p, l, a, alfa),
                _ => v,
            }
        }
    };
    Ok((v, avisos))
}

/// O codificador não grava o perfil de cor; aqui ele é incluído no arquivo (blocos VP8X e ICCP).
fn webp_com_perfil(v: &[u8], icc: &[u8], l: u32, a: u32, alfa: bool) -> Vec<u8> {
    let bloco = |nome: &[u8], d: &[u8]| {
        let mut b = nome.to_vec();
        b.extend((d.len() as u32).to_le_bytes());
        b.extend(d);
        if d.len() % 2 == 1 {
            b.push(0);
        }
        b
    };
    let (mut opcoes, resto) = if v.get(12..16) == Some(b"VP8X") { (v[20], &v[30..]) } else { (0, &v[12..]) };
    opcoes |= 0x20 | if alfa { 0x10 } else { 0 };
    let mut x = vec![opcoes, 0, 0, 0];
    x.extend(&(l - 1).to_le_bytes()[..3]);
    x.extend(&(a - 1).to_le_bytes()[..3]);
    let corpo = [b"WEBP".to_vec(), bloco(b"VP8X", &x), bloco(b"ICCP", icc), resto.to_vec()].concat();
    [b"RIFF".to_vec(), (corpo.len() as u32).to_le_bytes().to_vec(), corpo].concat()
}

// ---------------------------------------------------------------- imagens para PDF

const MARGEM: f32 = 28.35; // 1 cm

pub struct Album {
    pdf: Pdf,
    paginas: Vec<Ref>,
    proximo: i32,
}

impl Album {
    pub fn novo() -> Self {
        Self { pdf: Pdf::new(), paginas: vec![], proximo: 3 }
    }

    fn reservar(&mut self) -> Ref {
        self.proximo += 1;
        Ref::new(self.proximo - 1)
    }

    /// Uma página A4 por imagem, em pé ou deitada conforme a foto, sem ampliar imagem pequena.
    pub fn incluir(&mut self, bytes: &[u8]) -> Result<bool, String> {
        let f = abrir(bytes)?;
        let (l, a) = (f.img.width(), f.img.height());
        let deitou = !matches!(
            f.giro,
            Orientation::NoTransforms | Orientation::Rotate180 | Orientation::FlipHorizontal | Orientation::FlipVertical
        );
        let (vl, va) = if deitou { (a as f32, l as f32) } else { (l as f32, a as f32) };
        let (pl, pa) = if vl > va { (841.89, 595.28) } else { (595.28, 841.89) };
        let escala = ((pl - 2.0 * MARGEM) / vl).min((pa - 2.0 * MARGEM) / va).min(0.75);
        let (w, h) = (vl * escala, va * escala);
        let (x, y) = ((pl - w) / 2.0, (pa - h) / 2.0);

        let cinza = !f.img.color().has_color();
        let alfa = transparente(&f.img);
        let direto = f.formato == ImageFormat::Jpeg && matches!(f.cor_original, ExtendedColorType::L8 | ExtendedColorType::Rgb8);
        let compactar = |d: &[u8]| miniz_oxide::deflate::compress_to_vec_zlib(d, 6);
        let (filtro, dados) = if direto {
            (Filter::DctDecode, bytes.to_vec()) // o JPEG entra como está, sem perder qualidade
        } else if alfa || f.formato == ImageFormat::Png {
            let d = if cinza { f.img.to_luma8().into_raw() } else { f.img.to_rgb8().into_raw() };
            (Filter::FlateDecode, compactar(&d))
        } else {
            (Filter::DctDecode, jpeg(&f.img, None, 92)?)
        };
        let (pagina, imagem, conteudo) = (self.reservar(), self.reservar(), self.reservar());
        let mascara = alfa.then(|| self.reservar());
        let perfil = f.icc.is_some().then(|| self.reservar());

        let mut i = self.pdf.image_xobject(imagem, &dados);
        i.filter(filtro);
        i.width(l as i32).height(a as i32).bits_per_component(8);
        match perfil {
            Some(p) => i.color_space().icc_based(p),
            None if cinza => i.color_space().device_gray(),
            None => i.color_space().device_rgb(),
        }
        if let Some(m) = mascara {
            i.s_mask(m);
        }
        i.finish();
        if let Some(m) = mascara {
            let d: Vec<u8> = f.img.to_rgba8().pixels().map(|p| p.0[3]).collect();
            let d = compactar(&d);
            let mut s = self.pdf.image_xobject(m, &d);
            s.filter(Filter::FlateDecode);
            s.width(l as i32).height(a as i32).bits_per_component(8);
            s.color_space().device_gray();
        }
        if let (Some(p), Some(icc)) = (perfil, &f.icc) {
            self.pdf.icc_profile(p, icc).n(if cinza { 1 } else { 3 });
        }

        let mut c = Content::new();
        c.save_state().transform(matriz(f.giro, x, y, w, h)).x_object(Name(b"Im")).restore_state();
        let c = c.finish();
        self.pdf.stream(conteudo, &c);
        let mut p = self.pdf.page(pagina);
        p.parent(Ref::new(2)).media_box(Rect::new(0.0, 0.0, pl, pa)).contents(conteudo);
        p.resources().x_objects().pair(Name(b"Im"), imagem);
        p.finish();
        self.paginas.push(pagina);
        Ok(f.animada)
    }

    pub fn fechar(mut self, titulo: &str) -> Vec<u8> {
        self.pdf.catalog(Ref::new(1)).pages(Ref::new(2));
        let n = self.paginas.len() as i32;
        self.pdf.pages(Ref::new(2)).kids(self.paginas.iter().copied()).count(n);
        let info = self.reservar();
        self.pdf.document_info(info).title(TextStr(titulo));
        self.pdf.finish().to_vec()
    }
}

/// Posiciona a imagem na página já com o giro da câmera.
fn matriz(g: Orientation, x: f32, y: f32, w: f32, h: f32) -> [f32; 6] {
    match g {
        Orientation::NoTransforms => [w, 0.0, 0.0, h, x, y],
        Orientation::Rotate90 => [0.0, -h, w, 0.0, x, y + h],
        Orientation::Rotate180 => [-w, 0.0, 0.0, -h, x + w, y + h],
        Orientation::Rotate270 => [0.0, h, -w, 0.0, x + w, y],
        Orientation::FlipHorizontal => [-w, 0.0, 0.0, h, x + w, y],
        Orientation::FlipVertical => [w, 0.0, 0.0, -h, x, y + h],
        Orientation::Rotate90FlipH => [0.0, -h, -w, 0.0, x + w, y + h],
        Orientation::Rotate270FlipH => [0.0, h, w, 0.0, x, y],
    }
}

// ---------------------------------------------------------------- PDF para imagens

const PONTOS_POR_POLEGADA: f32 = 200.0;
const MAIOR_LADO: f32 = 8000.0;

/// Entrega cada página pronta a `gravar(número, total, bytes)`, sem guardar todas na memória.
pub fn paginas(dll: &Path, bytes: &[u8], saida: &str, gravar: &mut dyn FnMut(usize, usize, Vec<u8>) -> Result<(), String>) -> Result<(), String> {
    let doc = crate::pdf_entrada::abrir(dll, bytes)?;
    let n = doc.pages().len() as usize;
    for (i, p) in doc.pages().iter().enumerate() {
        let falha = || format!("Não foi possível desenhar a página {}.", i + 1);
        let (l, a) = (p.width().value, p.height().value);
        let e = (PONTOS_POR_POLEGADA / 72.0).min(MAIOR_LADO / l.max(a).max(1.0));
        let c = PdfRenderConfig::new().set_target_size((l * e).round().max(1.0) as Pixels, (a * e).round().max(1.0) as Pixels);
        let img = p.render_with_config(&c).and_then(|b| b.as_image()).map_err(|_| falha())?;
        let img = DynamicImage::ImageRgb8(img.to_rgb8());
        let v = if saida == "jpg" {
            jpeg(&img, None, 90)?
        } else {
            let mut v = Cursor::new(vec![]);
            img.write_to(&mut v, ImageFormat::Png).map_err(|_| falha())?;
            v.into_inner()
        };
        gravar(i + 1, n, v)?;
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    /// O giro feito pela matriz do PDF tem de dar o mesmo lugar que o giro dos pontos.
    #[test]
    fn matriz_confere_com_o_giro_da_imagem() {
        use Orientation::*;
        for g in [NoTransforms, Rotate90, Rotate180, Rotate270, FlipHorizontal, FlipVertical, Rotate90FlipH, Rotate270FlipH] {
            let mut i = image::RgbImage::new(4, 2);
            i.put_pixel(0, 0, image::Rgb([255, 0, 0])); // canto superior esquerdo
            let mut d = DynamicImage::ImageRgb8(i);
            d.apply_orientation(g);
            let (w, h) = (d.width() as f32, d.height() as f32);
            let achado = d.to_rgb8().enumerate_pixels().find(|p| p.2 .0[0] == 255).map(|p| (p.0, p.1)).unwrap();
            let m = matriz(g, 0.0, 0.0, w, h);
            let (u, v) = (0.5 / 4.0, 1.0 - 0.5 / 2.0);
            let (x, y) = (m[0] * u + m[2] * v + m[4], m[1] * u + m[3] * v + m[5]);
            assert_eq!((x as u32, (h - y) as u32), achado, "{g:?}");
        }
    }

    #[test]
    fn perfil_de_cor_no_webp_continua_legivel() {
        let px = vec![200u8; 5 * 3 * 3];
        let v = webp::Encoder::from_rgb(&px, 5, 3).encode_simple(false, 90.0).unwrap().to_vec();
        let mut icc = vec![7u8; 131];
        icc[16..20].copy_from_slice(b"RGB ");
        let f = abrir(&webp_com_perfil(&v, &icc, 5, 3, false)).unwrap();
        assert_eq!((f.img.width(), f.img.height(), f.icc), (5, 3, Some(icc)));
    }
}
