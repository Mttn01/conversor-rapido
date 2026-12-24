//! HTML para PDF pelo motor do Edge (WebView2), em janela oculta, sem scripts e sem rede.

use base64::Engine;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::Duration;
use tauri::webview::PageLoadEvent;
use tauri::{http, AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(Default)]
pub struct Trabalho {
    pub html: String,
    pub imagens: Vec<Vec<u8>>,
    pub cabecalho: String,
    pub rodape: String,
}

#[derive(Default)]
pub struct Fila(Mutex<HashMap<u64, Trabalho>>);

static CONTADOR: AtomicU64 = AtomicU64::new(1);
const POLITICA: &str = "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; font-src data:";

pub const ESTILO: &str = include_str!("impressao.css");

pub fn pagina(titulo: &str, corpo: &str) -> String {
    let t = titulo.replace('&', "&amp;").replace('<', "&lt;");
    format!("<!doctype html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\"><title>{t}</title><style>{ESTILO}</style></head><body>{corpo}</body></html>")
}

/// Responde a doc://localhost/<id>/ e doc://localhost/<id>/img/<n>.
pub fn servir(app: &AppHandle, caminho: &str) -> http::Response<Vec<u8>> {
    let partes: Vec<&str> = caminho.trim_matches('/').split('/').collect();
    let fila = app.state::<Fila>();
    let fila = fila.0.lock().unwrap();
    let achado = partes.first().and_then(|p| p.parse().ok()).and_then(|id: u64| fila.get(&id));
    let resposta = http::Response::builder().header("Content-Security-Policy", POLITICA).header("X-DNS-Prefetch-Control", "off");
    match (achado, &partes[..]) {
        (Some(t), [_]) => resposta.header("Content-Type", "text/html; charset=utf-8").body(t.html.clone().into_bytes()),
        (Some(t), [_, "img", n]) => match n.parse::<usize>().ok().and_then(|n| t.imagens.get(n)) {
            Some(b) => resposta.header("Content-Type", tipo(b)).body(b.clone()),
            None => resposta.status(404).body(vec![]),
        },
        _ => resposta.status(404).body(vec![]),
    }
    .unwrap()
}

fn tipo(b: &[u8]) -> &'static str {
    match b {
        [0x89, b'P', ..] => "image/png",
        [0xFF, 0xD8, ..] => "image/jpeg",
        [b'G', b'I', b'F', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', ..] => "image/webp",
        [b'B', b'M', ..] => "image/bmp",
        _ if String::from_utf8_lossy(&b[..b.len().min(1000)]).contains("<svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

pub fn imprimir(app: &AppHandle, t: Trabalho) -> Result<Vec<u8>, String> {
    let id = CONTADOR.fetch_add(1, Ordering::Relaxed);
    let moldura = !t.cabecalho.is_empty() || !t.rodape.is_empty();
    let vazio = |s: &str| if s.is_empty() { "<span></span>".to_string() } else { s.to_string() };
    let opcoes = serde_json::json!({
        "printBackground": true, "preferCSSPageSize": true, "generateTaggedPDF": true, "generateDocumentOutline": true,
        "displayHeaderFooter": moldura, "headerTemplate": vazio(&t.cabecalho), "footerTemplate": vazio(&t.rodape),
    });
    app.state::<Fila>().0.lock().unwrap().insert(id, t);
    let r = imprimir_id(app, id, opcoes.to_string());
    app.state::<Fila>().0.lock().unwrap().remove(&id);
    r
}

fn imprimir_id(app: &AppHandle, id: u64, opcoes: String) -> Result<Vec<u8>, String> {
    let falha = |e: String| format!("O Windows não conseguiu gerar o PDF ({e}).");
    let (carregou, espera) = channel();
    let url: tauri::Url = format!("doc://localhost/{id}/").parse().unwrap();
    let janela = WebviewWindowBuilder::new(app, format!("impressao-{id}"), WebviewUrl::CustomProtocol(url))
        .additional_browser_args(crate::SEM_REDE)
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .on_navigation(|u| u.scheme() == "doc" || u.host_str() == Some("doc.localhost"))
        .on_page_load(move |_, p| {
            if p.event() == PageLoadEvent::Finished {
                let _ = carregou.send(());
            }
        })
        .build()
        .map_err(|e| falha(e.to_string()))?;
    let r = (|| {
        espera.recv_timeout(Duration::from_secs(90)).map_err(|_| falha("a página demorou demais para abrir".into()))?;
        let (enviar, receber) = channel::<Result<String, String>>();
        janela
            .with_webview(move |w| {
                let erro = enviar.clone();
                if let Err(e) = unsafe { pedir_pdf(&w, &opcoes, enviar) } {
                    let _ = erro.send(Err(e.to_string()));
                }
            })
            .map_err(|e| falha(e.to_string()))?;
        let json = receber
            .recv_timeout(Duration::from_secs(300))
            .map_err(|_| falha("a impressão demorou demais".into()))?
            .map_err(falha)?;
        let v: serde_json::Value = serde_json::from_str(&json).map_err(|e| falha(e.to_string()))?;
        let dados = v["data"].as_str().ok_or_else(|| falha("resposta vazia".into()))?;
        base64::engine::general_purpose::STANDARD.decode(dados).map_err(|e| falha(e.to_string()))
    })();
    let _ = janela.destroy();
    r
}

unsafe fn pedir_pdf(
    w: &tauri::webview::PlatformWebview,
    opcoes: &str,
    enviar: std::sync::mpsc::Sender<Result<String, String>>,
) -> windows::core::Result<()> {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::core::HSTRING;
    let resposta = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |r, json| {
        let _ = enviar.send(r.map(|_| json).map_err(|e| e.to_string()));
        Ok(())
    }));
    w.controller()
        .CoreWebView2()?
        .CallDevToolsProtocolMethod(&HSTRING::from("Page.printToPDF"), &HSTRING::from(opcoes), &resposta)
}
