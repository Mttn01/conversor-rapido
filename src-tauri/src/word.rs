//! Word para PDF usando o Microsoft Word instalado, por automação (COM).

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CLASSES_ROOT, KEY_READ};

pub fn instalado() -> bool {
    let mut k = HKEY::default();
    unsafe {
        let ok = RegOpenKeyExW(HKEY_CLASSES_ROOT, w!("Word.Application\\CLSID"), None, KEY_READ, &mut k).is_ok();
        if ok {
            let _ = RegCloseKey(k);
        }
        ok
    }
}

// Somente leitura, sem macros, sem janelas. A senha falsa faz arquivo protegido dar erro em vez de perguntar.
const ROTEIRO: &str = r#"
$ErrorActionPreference = 'Stop'
$w = New-Object -ComObject Word.Application
try {
  $w.Visible = $false
  $w.DisplayAlerts = 0
  $w.AutomationSecurity = 3
  $d = $w.Documents.Open($env:CONVERSOR_ENTRADA, $false, $true, $false, 'x')
  $d.ExportAsFixedFormat($env:CONVERSOR_SAIDA, 17)
  $d.Close(0)
} finally { $w.Quit(0) }
"#;

/// Trabalha sobre uma cópia temporária; o original nem é aberto pelo Word.
pub fn para_pdf(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let pasta = std::env::temp_dir().join(format!("conversor-{}-{:?}", std::process::id(), Instant::now()).replace([' ', '{', '}', ':', ','], ""));
    std::fs::create_dir_all(&pasta).map_err(|e| e.to_string())?;
    let r = executar(bytes, &pasta);
    let _ = std::fs::remove_dir_all(&pasta);
    r
}

fn executar(bytes: &[u8], pasta: &Path) -> Result<Vec<u8>, String> {
    let (entrada, saida) = (pasta.join("entrada.docx"), pasta.join("saida.pdf"));
    std::fs::write(&entrada, bytes).map_err(|e| e.to_string())?;
    let raiz = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let mut p = Command::new(format!("{raiz}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", ROTEIRO])
        .env("CONVERSOR_ENTRADA", &entrada)
        .env("CONVERSOR_SAIDA", &saida)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000) // sem janela
        .spawn()
        .map_err(|e| e.to_string())?;
    let inicio = Instant::now();
    loop {
        match p.try_wait().map_err(|e| e.to_string())? {
            Some(s) if s.success() => break,
            Some(_) => return Err("o Word recusou o arquivo".into()),
            None if inicio.elapsed() > Duration::from_secs(120) => {
                let _ = p.kill();
                return Err("o Word demorou demais".into());
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    std::fs::read(&saida).map_err(|e| e.to_string())
}
