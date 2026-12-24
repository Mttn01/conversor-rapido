//! Conversa com a página oculta que lê .docx e HTML (src/motor.ts).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

#[derive(Deserialize, Default)]
pub struct Resultado {
    pub html: String,
    pub cabecalho: String,
    pub rodape: String,
    pub avisos: Vec<String>,
}

type Resposta = Result<Resultado, String>;

#[derive(Default)]
pub struct Motor {
    pronto: AtomicBool,
    dados: Mutex<HashMap<u64, Vec<u8>>>,
    espera: Mutex<HashMap<u64, Sender<Resposta>>>,
}

static CONTADOR: AtomicU64 = AtomicU64::new(1);

#[derive(Serialize, Clone)]
struct Tarefa {
    id: u64,
    tipo: &'static str,
}

#[tauri::command]
pub fn motor_pronto(m: State<Motor>) {
    m.pronto.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub fn motor_dados(m: State<Motor>, id: u64) -> tauri::ipc::Response {
    tauri::ipc::Response::new(m.dados.lock().unwrap().remove(&id).unwrap_or_default())
}

#[tauri::command]
pub fn motor_resultado(m: State<Motor>, id: u64, resultado: Option<Resultado>, erro: Option<String>) {
    if let Some(s) = m.espera.lock().unwrap().remove(&id) {
        let _ = s.send(resultado.ok_or_else(|| erro.unwrap_or_default()));
    }
}

/// `tipo`: Word como "estrutura" (rumo ao MD) ou "visual" (rumo ao PDF); página como "html" (MD) ou "pagina" (PDF).
pub fn ler(app: &AppHandle, bytes: Vec<u8>, tipo: &'static str) -> Resposta {
    let m = app.state::<Motor>();
    let defeito = "O leitor de documentos não respondeu. Feche o programa, abra de novo e tente outra vez.";
    if app.get_webview_window("motor").is_none() {
        m.pronto.store(false, Ordering::SeqCst);
        WebviewWindowBuilder::new(app, "motor", WebviewUrl::App("motor.html".into()))
            .additional_browser_args(crate::SEM_REDE)
            .visible(false)
            .focused(false)
            .skip_taskbar(true)
            .build()
            .map_err(|_| defeito.to_string())?;
    }
    let inicio = Instant::now();
    while !m.pronto.load(Ordering::SeqCst) {
        if inicio.elapsed() > Duration::from_secs(30) {
            return Err(defeito.into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let id = CONTADOR.fetch_add(1, Ordering::Relaxed);
    let (enviar, receber) = channel();
    m.dados.lock().unwrap().insert(id, bytes);
    m.espera.lock().unwrap().insert(id, enviar);
    app.emit_to("motor", "motor-tarefa", Tarefa { id, tipo }).map_err(|_| defeito.to_string())?;
    match receber.recv_timeout(Duration::from_secs(180)) {
        Ok(Ok(r)) => Ok(r),
        Ok(Err(e)) => {
            eprintln!("motor: {e}");
            Err("Este arquivo está danificado ou tem algo que o programa não consegue ler.".into())
        }
        Err(_) => {
            // Uma tarefa presa travaria as próximas: a página oculta é recriada na próxima vez.
            m.espera.lock().unwrap().remove(&id);
            if let Some(j) = app.get_webview_window("motor") {
                let _ = j.destroy();
            }
            Err("Este arquivo demorou demais para ser lido.".into())
        }
    }
}
