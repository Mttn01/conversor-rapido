mod conversao;
mod docx_saida;
mod html;
mod imagens;
mod impressao;
mod md_entrada;
mod md_saida;
mod modelo;
mod motor;
mod pdf_entrada;
mod planilhas;
mod word;

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

/// O motor do Edge faz acessos próprios em segundo plano e tenta usar a conta Microsoft do Windows
/// (OneAuth). Aqui isso é desligado e nenhum endereço
/// de fora do computador é encontrado. Todas as janelas precisam usar o mesmo texto.
pub const SEM_REDE: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,\
    msOneAuthWAM,msLoadOneAuthInBackground,msForceOneAuthWAM \
    --disable-background-networking --disable-component-update --disable-domain-reliability --disable-sync --no-pings \
    --host-resolver-rules=\"MAP * ~NOTFOUND , EXCLUDE *.localhost , EXCLUDE localhost\"";

#[derive(Serialize)]
struct Saida {
    id: &'static str,
    rotulo: &'static str,
}

#[derive(Serialize)]
struct Info {
    caminho: String,
    nome: String,
    tamanho: u64,
    tipo: String,
    saidas: Vec<Saida>,
    erro: Option<String>,
}

#[derive(Serialize)]
struct Feito {
    arquivo: String,
    nome: String,
    /// Verdadeiro quando o resultado é uma pasta com vários arquivos.
    pasta: bool,
    avisos: Vec<String>,
}

impl From<conversao::Feito> for Feito {
    fn from(f: conversao::Feito) -> Self {
        Feito {
            nome: f.arquivo.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            pasta: f.arquivo.is_dir(),
            arquivo: f.arquivo.to_string_lossy().into_owned(),
            avisos: f.avisos,
        }
    }
}

#[derive(Serialize)]
struct Juntado {
    feito: Feito,
    /// Posição na lista e motivo de cada imagem que ficou de fora.
    falhas: Vec<(usize, String)>,
}

#[derive(Serialize)]
struct Ambiente {
    word: bool,
    aceitos: &'static str,
}

#[derive(Serialize, Clone)]
struct Andamento<'a> {
    id: u64,
    pct: f32,
    etapa: &'a str,
}

/// Uma conversão por vez: o leitor de PDF e o de Word são únicos.
#[derive(Default)]
struct Vez(Mutex<()>);

#[tauri::command]
fn ambiente() -> Ambiente {
    Ambiente { word: word::instalado(), aceitos: conversao::ACEITOS }
}

#[tauri::command]
async fn analisar(caminhos: Vec<String>) -> Vec<Info> {
    caminhos
        .into_iter()
        .map(|caminho| {
            let p = Path::new(&caminho);
            let nome = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let tipo = conversao::extensao(p);
            let saidas: Vec<Saida> = conversao::saidas(&tipo).iter().map(|s| Saida { id: s.0, rotulo: s.1 }).collect();
            let meta = std::fs::metadata(p);
            let erro = match &meta {
                Err(_) => Some("O programa não conseguiu acessar este arquivo.".to_string()),
                Ok(m) if m.is_dir() => Some("Isto é uma pasta. Solte os arquivos que estão dentro dela.".into()),
                Ok(_) if saidas.is_empty() => Some(conversao::recusa(&tipo)),
                Ok(_) => None,
            };
            let tamanho = meta.map(|m| m.len()).unwrap_or(0);
            Info { caminho, nome, tamanho, tipo, saidas, erro }
        })
        .collect()
}

#[tauri::command]
async fn escolher_arquivos(app: AppHandle) -> Vec<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut d = app.dialog().file().add_filter("Arquivos aceitos", conversao::EXTENSOES);
    if let Some(j) = app.get_webview_window("principal") {
        d = d.set_parent(&j);
    }
    let (enviar, receber) = std::sync::mpsc::channel();
    d.pick_files(move |f| {
        let _ = enviar.send(f);
    });
    tauri::async_runtime::spawn_blocking(move || receber.recv().ok().flatten())
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|f| f.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

#[tauri::command]
async fn converter(app: AppHandle, id: u64, caminho: String, saida: String) -> Result<Feito, String> {
    let aviso = app.clone();
    executar(app, caminho, saida, move |pct, etapa| {
        let _ = aviso.emit_to("principal", "andamento", Andamento { id, pct, etapa });
    })
    .await
}

async fn executar(app: AppHandle, caminho: String, saida: String, andamento: impl Fn(f32, &str) + Send + 'static) -> Result<Feito, String> {
    // Fora da linha principal, para a janela nunca travar. Uma falha grave derruba só este arquivo.
    tauri::async_runtime::spawn_blocking(move || {
        let vez = app.state::<Vez>();
        let _vez = vez.0.lock().unwrap_or_else(|e| e.into_inner());
        conversao::converter(&app, &pdfium_dll(&app), Path::new(&caminho), &saida, &andamento).map(Feito::from)
    })
    .await
    .unwrap_or_else(|_| Err("Algo neste arquivo o programa não conseguiu tratar. Os outros arquivos continuam normalmente.".into()))
}

#[tauri::command]
async fn juntar_imagens(app: AppHandle, ids: Vec<u64>, caminhos: Vec<String>) -> Result<Juntado, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let vez = app.state::<Vez>();
        let _vez = vez.0.lock().unwrap_or_else(|e| e.into_inner());
        let entradas: Vec<PathBuf> = caminhos.into_iter().map(PathBuf::from).collect();
        let (f, falhas) = conversao::juntar(&entradas, &|i| {
            if let Some(&id) = ids.get(i) {
                let _ = app.emit_to("principal", "andamento", Andamento { id, pct: 0.9, etapa: "Colocando no PDF" });
            }
        })?;
        Ok(Juntado { feito: f.into(), falhas })
    })
    .await
    .unwrap_or_else(|_| Err("O programa não conseguiu juntar estas imagens. Tente converter uma por vez.".into()))
}

fn pdfium_dll(app: &AppHandle) -> PathBuf {
    app.path().resource_dir().unwrap_or_default().join("pdfium.dll")
}

#[tauri::command]
fn abrir(caminho: String) -> Result<(), String> {
    if !Path::new(&caminho).exists() {
        return Err("O arquivo convertido não está mais nesse lugar.".into());
    }
    tauri_plugin_opener::open_path(&caminho, None::<&str>)
        .map_err(|_| "O Windows não encontrou um programa para abrir este arquivo. Use \"Abrir pasta\".".into())
}

#[tauri::command]
fn mostrar_na_pasta(caminho: String) -> Result<(), String> {
    tauri_plugin_opener::reveal_item_in_dir(&caminho).map_err(|_| "A pasta não foi encontrada.".into())
}

/// Uso sem janela, para testes: conversor.exe --converter <saida> <relatorio.json> <arquivos...>
fn pedido_sem_janela() -> Option<(String, PathBuf, Vec<String>)> {
    let mut a = std::env::args().skip(1);
    (a.next()? == "--converter").then_some(())?;
    Some((a.next()?, a.next()?.into(), a.collect()))
}

pub fn iniciar() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(motor::Motor::default())
        .manage(impressao::Fila::default())
        .manage(Vez::default())
        .register_uri_scheme_protocol("doc", |c, r| impressao::servir(c.app_handle(), r.uri().path()))
        .invoke_handler(tauri::generate_handler![
            ambiente,
            analisar,
            escolher_arquivos,
            converter,
            juntar_imagens,
            abrir,
            mostrar_na_pasta,
            motor::motor_pronto,
            motor::motor_dados,
            motor::motor_resultado
        ])
        .setup(|app| {
            if let Some((saida, relatorio, arquivos)) = pedido_sem_janela() {
                let app = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let mut r = vec![];
                    if saida == "juntar" {
                        r.push(match juntar_imagens(app.clone(), vec![], arquivos.clone()).await {
                            Ok(j) => serde_json::json!({"entrada": "juntar", "ok": true, "arquivo": j.feito.arquivo, "avisos": j.feito.avisos, "falhas": j.falhas, "ms": 0}),
                            Err(e) => serde_json::json!({"entrada": "juntar", "ok": false, "erro": e, "ms": 0}),
                        });
                    }
                    for a in arquivos.into_iter().filter(|_| saida != "juntar") {
                        let t = std::time::Instant::now();
                        let f = executar(app.clone(), a.clone(), saida.clone(), |_, _| {}).await;
                        let ms = t.elapsed().as_millis() as u64;
                        r.push(match f {
                            Ok(f) => serde_json::json!({"entrada": a, "ok": true, "arquivo": f.arquivo, "avisos": f.avisos, "ms": ms}),
                            Err(e) => serde_json::json!({"entrada": a, "ok": false, "erro": e, "ms": ms}),
                        });
                    }
                    let _ = std::fs::write(relatorio, serde_json::to_string_pretty(&r).unwrap_or_default());
                    app.exit(0);
                });
                return Ok(());
            }
            let j = WebviewWindowBuilder::new(app, "principal", WebviewUrl::App("index.html".into()))
                .title("Conversor")
                .additional_browser_args(SEM_REDE)
                .inner_size(860.0, 640.0)
                .min_inner_size(520.0, 420.0)
                .center()
                .build()?;
            // A janela oculta do motor não pode manter o programa vivo.
            let app = app.handle().clone();
            j.on_window_event(move |e| {
                if matches!(e, tauri::WindowEvent::Destroyed) {
                    app.exit(0);
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("falha ao iniciar o Conversor")
        .run(|_, e| {
            // Sem isto, fechar a última janela de impressão encerraria o uso sem janela.
            if let tauri::RunEvent::ExitRequested { api, code: None, .. } = e {
                api.prevent_exit();
            }
        });
}
