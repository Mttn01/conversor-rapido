//! Excel (.xlsx) para CSV e CSV para Excel.

use calamine::{DataRef, Reader, SheetType, Xlsx};
use regex::Regex;
use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

/// Como o Windows desta pessoa escreve números e listas; é o que o Excel dela espera em um CSV.
pub struct Regional {
    pub separador: u8,
    pub decimal: char,
    pub dia_primeiro: bool,
}

pub fn regional() -> Regional {
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL, LOCALE_SLIST, LOCALE_SSHORTDATE};
    let ler = |t| {
        let mut b = [0u16; 40];
        let n = unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), t, Some(&mut b)) };
        String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize])
    };
    let decimal = if ler(LOCALE_SDECIMAL) == "," { ',' } else { '.' };
    let separador = match ler(LOCALE_SLIST).as_bytes() {
        [b';'] => b';',
        [b','] if decimal != ',' => b',',
        _ if decimal == ',' => b';',
        _ => b',',
    };
    Regional { separador, decimal, dia_primeiro: ler(LOCALE_SSHORTDATE).to_lowercase().starts_with('d') }
}

fn numero(v: f64, decimal: char) -> String {
    // O Excel guarda 15 algarismos; sem isso, 0,1+0,2 sairia como 0,30000000000000004.
    let v: f64 = format!("{v:.14e}").parse().unwrap_or(v);
    let t = if v != 0.0 && (v.abs() >= 1e21 || v.abs() < 1e-9) { format!("{v:E}") } else { v.to_string() };
    t.replace('.', &decimal.to_string())
}

fn texto(d: &DataRef, r: &Regional) -> String {
    match d {
        DataRef::Int(i) => i.to_string(),
        DataRef::Float(f) => numero(*f, r.decimal),
        DataRef::String(s) => s.clone(),
        DataRef::SharedString(s) => s.to_string(),
        DataRef::Bool(b) => if *b { "VERDADEIRO" } else { "FALSO" }.into(),
        DataRef::DateTime(d) if d.is_duration() => {
            let s = (d.as_f64() * 86400.0).round() as i64;
            format!("{}{}:{:02}:{:02}", if s < 0 { "-" } else { "" }, s.abs() / 3600, s.abs() / 60 % 60, s.abs() % 60)
        }
        DataRef::DateTime(d) => {
            let (a, m, dia, h, min, s, _) = d.to_ymd_hms_milli();
            let hora = format!("{h:02}:{min:02}:{s:02}");
            if d.as_f64() < 1.0 {
                return hora;
            }
            let data = if r.dia_primeiro { format!("{dia:02}/{m:02}/{a:04}") } else { format!("{a:04}-{m:02}-{dia:02}") };
            if d.as_f64().fract() == 0.0 { data } else { format!("{data} {hora}") }
        }
        DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => s.clone(),
        DataRef::Error(e) => e.to_string(),
        DataRef::Empty => String::new(),
    }
}

pub struct Aba {
    pub nome: String,
    pub csv: Vec<u8>,
}

pub fn para_csv(bytes: Vec<u8>, r: &Regional, andamento: &dyn Fn(f32)) -> Result<(Vec<Aba>, Vec<String>), String> {
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err("Esta planilha está protegida por senha ou no formato antigo (.xls). Salve uma cópia .xlsx sem senha.".into());
    }
    let ruim = "Esta planilha está danificada ou não é um Excel de verdade.";
    let mut x: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(|_| ruim)?;
    let folhas: Vec<(String, SheetType)> = x.sheets_metadata().iter().map(|s| (s.name.clone(), s.typ)).collect();
    let (mut abas, mut avisos, mut vazias, mut sem_valor) = (vec![], vec![], vec![], 0);
    let total = folhas.len().max(1);
    for (i, (nome, tipo)) in folhas.into_iter().enumerate() {
        if tipo != SheetType::WorkSheet {
            avisos.push(format!("A aba \"{nome}\" é só um gráfico e ficou de fora."));
            continue;
        }
        let mut celulas: Vec<((u32, u32), String)> = vec![];
        {
            let mut l = x.worksheet_cells_reader(&nome).map_err(|_| ruim)?;
            while let Some(c) = l.next_cell().map_err(|_| ruim)? {
                if *c.get_value() != DataRef::Empty {
                    celulas.push((c.get_position(), texto(c.get_value(), r)));
                }
            }
        }
        {
            // Fórmula sem resultado gravado: acontece em planilhas criadas por outros programas.
            let tem: HashSet<(u32, u32)> = celulas.iter().map(|c| c.0).collect();
            let mut l = x.worksheet_cells_reader(&nome).map_err(|_| ruim)?;
            while let Ok(Some(f)) = l.next_formula() {
                sem_valor += (!f.get_value().is_empty() && !tem.contains(&f.get_position())) as usize;
            }
        }
        celulas.retain(|c| !c.1.is_empty());
        if celulas.is_empty() {
            vazias.push(nome);
            continue;
        }
        celulas.sort_by_key(|c| c.0);
        abas.push(Aba { nome, csv: escrever_csv(&celulas, r.separador)? });
        andamento((i + 1) as f32 / total as f32);
    }
    if sem_valor > 0 {
        avisos.push(format!("Fórmulas sem resultado gravado ficaram vazias ({sem_valor}). Abra a planilha no Excel, salve e converta de novo."));
    }
    if abas.is_empty() {
        return Err(if sem_valor > 0 { avisos.pop().unwrap() } else { "Esta planilha não tem nenhum dado.".into() });
    }
    if !vazias.is_empty() {
        avisos.push(format!("Abas vazias ficaram de fora: {}.", vazias.join(", ")));
    }
    let nome_sep = if r.separador == b';' { "ponto e vírgula" } else { "vírgula" };
    avisos.push(format!("Colunas separadas por {nome_sep}, como o Excel deste computador espera. Fórmulas viraram valores; cores e gráficos não existem em CSV."));
    Ok((abas, avisos))
}

fn escrever_csv(c: &[((u32, u32), String)], separador: u8) -> Result<Vec<u8>, String> {
    let linhas = c.last().map_or(0, |x| x.0 .0) as usize + 1;
    let colunas = c.iter().map(|x| x.0 .1).max().unwrap_or(0) as usize + 1;
    // Uma célula perdida no fim da planilha não pode gerar um arquivo gigante.
    let completar = linhas * colunas <= 20_000_000.max(c.len() * 50);
    let falha = "Não foi possível escrever o CSV.";
    let mut saida = b"\xEF\xBB\xBF".to_vec(); // para o Excel reconhecer os acentos
    {
        let mut w = csv::WriterBuilder::new().delimiter(separador).flexible(true).terminator(csv::Terminator::CRLF).from_writer(&mut saida);
        let mut i = 0;
        for l in 0..linhas as u32 {
            let mut reg: Vec<&str> = vec![];
            while i < c.len() && c[i].0 .0 == l {
                reg.resize(c[i].0 .1 as usize, "");
                reg.push(&c[i].1);
                i += 1;
            }
            if completar || reg.is_empty() {
                reg.resize(if completar { colunas } else { 1 }, "");
            }
            w.write_record(&reg).map_err(|_| falha)?;
        }
        w.flush().map_err(|_| falha)?;
    }
    Ok(saida)
}

// ---------------------------------------------------------------- CSV para Excel

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tipo {
    Texto,
    /// Separador decimal usado na coluna
    Numero(char),
    /// Só números que valem nas duas escritas, como 1.234
    Ambiguo,
    /// Ordem: 'd' dia/mês/ano, 'm' mês/dia/ano, 'a' ano-mês-dia
    Data(char),
}

struct Moldes {
    br: Regex,
    en: Regex,
    data: Regex,
    iso: Regex,
}

fn moldes() -> Moldes {
    let r = |t: &str| Regex::new(t).unwrap();
    Moldes {
        br: r(r"^-?(?:0|[1-9]\d{0,2}(?:\.\d{3})+|[1-9]\d*)(?:,\d+)?$"),
        en: r(r"^-?(?:0|[1-9]\d{0,2}(?:,\d{3})+|[1-9]\d*)(?:\.\d+)?$"),
        data: r(r"^(\d{1,2})/(\d{1,2})/(\d{4})(?: (\d{1,2}):(\d{2})(?::(\d{2}))?)?$"),
        iso: r(r"^(\d{4})-(\d{2})-(\d{2})(?:[ T](\d{2}):(\d{2})(?::(\d{2}))?)?$"),
    }
}

fn vazio(t: &str) -> bool {
    matches!(t.trim().to_lowercase().as_str(), "" | "-" | "n/d" | "n/a" | "nan" | "null" | "#n/d" | "#n/a")
}

/// Só converte a coluna se todos os valores concordarem. Códigos com zero à esquerda,
/// CPF, telefone e números longos continuam texto, para nenhum algarismo se perder.
fn tipo_da_coluna<'a>(v: impl Iterator<Item = &'a str> + Clone, separador: u8, m: &Moldes) -> Tipo {
    let v = v.map(str::trim).filter(|t| !vazio(t));
    if v.clone().next().is_none() {
        return Tipo::Texto;
    }
    if v.clone().all(|t| m.iso.is_match(t)) && v.clone().all(|t| data(t, 'a', m).is_some()) {
        return Tipo::Data('a');
    }
    if v.clone().all(|t| m.data.is_match(t)) {
        let maior = |g: usize| v.clone().filter_map(|t| m.data.captures(t)?[g].parse::<u8>().ok()).max().unwrap_or(0);
        let ordem = match (maior(1), maior(2)) {
            (13.., ..=12) => 'd',
            (..=12, 13..) => 'm',
            (..=12, ..=12) if separador == b';' => 'd',
            _ => return Tipo::Texto, // 03/04/2026 é ambíguo em arquivo de outro país
        };
        return if v.clone().all(|t| data(t, ordem, m).is_some()) { Tipo::Data(ordem) } else { Tipo::Texto };
    }
    if v.clone().any(|t| t.bytes().filter(u8::is_ascii_digit).count() > 15) {
        return Tipo::Texto;
    }
    let (br, en) = (v.clone().all(|t| m.br.is_match(t)), v.clone().all(|t| m.en.is_match(t)));
    match (br, en) {
        (true, true) if v.clone().any(|t| t.contains(['.', ','])) => Tipo::Ambiguo,
        (true, true) => Tipo::Numero(','), // só inteiros
        (true, false) => Tipo::Numero(','),
        (false, true) => Tipo::Numero('.'),
        _ => Tipo::Texto,
    }
}

fn data(t: &str, ordem: char, m: &Moldes) -> Option<ExcelDateTime> {
    let c = if ordem == 'a' { m.iso.captures(t)? } else { m.data.captures(t)? };
    let n = |i: usize| c.get(i).map_or(Some(0), |x| x.as_str().parse::<u16>().ok());
    let (a, me, d) = match ordem {
        'a' => (n(1)?, n(2)?, n(3)?),
        'm' => (n(3)?, n(1)?, n(2)?),
        _ => (n(3)?, n(2)?, n(1)?),
    };
    ExcelDateTime::from_ymd(a, me as u8, d as u8).ok()?.and_hms(n(4)?, n(5)? as u8, n(6)? as f64).ok()
}

/// (valor, casas decimais, tem separador de milhar)
fn valor(t: &str, decimal: char) -> Option<(f64, usize, bool)> {
    let milhar = if decimal == ',' { '.' } else { ',' };
    let casas = t.split_once(decimal).map_or(0, |x| x.1.len());
    let v = t.replace(milhar, "").replace(decimal, ".").parse().ok()?;
    Some((v, casas, t.contains(milhar)))
}

fn registros(t: &str, separador: u8, limite: usize) -> Result<Vec<csv::StringRecord>, String> {
    csv::ReaderBuilder::new()
        .delimiter(separador)
        .flexible(true)
        .has_headers(false)
        .from_reader(t.as_bytes())
        .records()
        .take(limite)
        .collect::<Result<_, _>>()
        .map_err(|_| "Este CSV está danificado e não pôde ser lido.".into())
}

fn achar_separador(t: &str) -> u8 {
    for s in [b'\t', b';', b'|', b','] {
        let Ok(r) = registros(t, s, 60) else { continue };
        let mut m: HashMap<usize, usize> = HashMap::new();
        r.iter().for_each(|l| *m.entry(l.len()).or_default() += 1);
        if m.into_iter().any(|(campos, vezes)| campos > 1 && vezes * 10 >= r.len() * 8) {
            return s;
        }
    }
    let conta = |c: u8| t.bytes().take(20_000).filter(|b| *b == c).count();
    if conta(b';') > conta(b',') { b';' } else { b',' }
}

pub fn para_xlsx(texto: &str, nome: &str) -> Result<(Vec<u8>, Vec<String>), String> {
    let texto = texto.replace("\r\n", "\n"); // dentro das células o Excel usa só \n
    let (texto, declarado) = match texto.split_once('\n') {
        Some((l, resto)) if l.trim_end().len() == 5 && l.starts_with("sep=") => (resto, Some(l.as_bytes()[4])),
        _ => (texto.as_str(), None),
    };
    let separador = declarado.unwrap_or_else(|| achar_separador(texto));
    let r = registros(texto, separador, usize::MAX)?;
    let colunas = r.iter().map(|l| l.len()).max().unwrap_or(0);
    if r.iter().all(|l| l.iter().all(|c| c.trim().is_empty())) {
        return Err("Este CSV não tem nenhum dado.".into());
    }
    if r.len() > 1_048_576 || colunas > 16_384 {
        return Err("Este CSV passa do limite do Excel (1.048.576 linhas ou 16.384 colunas).".into());
    }
    if r.iter().flatten().any(|c| c.chars().count() > 32_767) {
        return Err("Uma célula deste CSV passa do limite do Excel (32.767 letras).".into());
    }
    let m = moldes();
    let dado = |t: &str| m.br.is_match(t) || m.en.is_match(t) || m.data.is_match(t) || m.iso.is_match(t);
    let cabecalho = r.len() > 1 && r[0].iter().any(|c| !c.trim().is_empty()) && !r[0].iter().any(|c| dado(c.trim()));
    let corpo = &r[cabecalho as usize..];
    let mut avisos = vec![];
    let mut tipos: Vec<Tipo> = (0..colunas).map(|c| tipo_da_coluna(corpo.iter().filter_map(|l| l.get(c)), separador, &m)).collect();
    if tipos.contains(&Tipo::Ambiguo) {
        // As outras colunas mostram se o arquivo usa vírgula ou ponto nos decimais.
        let usa = |d: char| tipos.iter().enumerate().any(|(c, t)| *t == Tipo::Numero(d) && corpo.iter().filter_map(|l| l.get(c)).any(|x| x.contains(['.', ','])));
        let decimal = match (usa(','), usa('.')) {
            (true, false) => ',',
            (false, true) => '.',
            _ => {
                let (d, nome) = if separador == b',' { ('.', "ponto") } else { (',', "vírgula") };
                avisos.push(format!("Há números que podem ser lidos de dois jeitos, como 1.234. Eles foram lidos com {nome} nos decimais: confira."));
                d
            }
        };
        tipos.iter_mut().filter(|t| **t == Tipo::Ambiguo).for_each(|t| *t = Tipo::Numero(decimal));
    }

    let falha = |e: rust_xlsxwriter::XlsxError| format!("Não foi possível montar a planilha ({e}).");
    let negrito = Format::new().set_bold();
    let mut w = Workbook::new();
    let p = w.add_worksheet();
    let limpo: String = nome.chars().filter(|c| !"[]:*?/\\".contains(*c)).take(31).collect();
    let limpo = limpo.trim_matches(['\'', ' ']);
    if !limpo.is_empty() {
        p.set_name(limpo).map_err(falha)?;
    }
    if cabecalho {
        for (c, t) in r[0].iter().enumerate() {
            p.write_string_with_format(0, c as u16, t, &negrito).map_err(falha)?;
        }
        p.set_freeze_panes(1, 0).map_err(falha)?;
    }
    for (c, tipo) in tipos.iter().enumerate() {
        let col = c as u16;
        let celulas = || corpo.iter().enumerate().filter_map(|(i, l)| Some(((i + cabecalho as usize) as u32, l.get(c)?))).filter(|x| !x.1.is_empty());
        // Casas decimais e milhar só entram no formato se a coluna inteira for igual.
        let formato = match tipo {
            Tipo::Numero(d) => {
                let v: Vec<_> = celulas().filter_map(|x| valor(x.1.trim(), *d)).collect();
                let casas = v.first().map_or(0, |x| x.1);
                let milhar = v.iter().any(|x| x.2);
                (v.iter().all(|x| x.1 == casas) && (casas > 0 || milhar)).then(|| {
                    let base = if milhar { "#,##0" } else { "0" };
                    Format::new().set_num_format(if casas > 0 { format!("{base}.{}", "0".repeat(casas)) } else { base.into() })
                })
            }
            Tipo::Data(_) => {
                let hora = celulas().any(|x| x.1.contains(':'));
                Some(Format::new().set_num_format(if hora { "dd/mm/yyyy hh:mm:ss" } else { "dd/mm/yyyy" }))
            }
            _ => None,
        };
        for (l, t) in celulas() {
            let limpo = t.trim();
            match tipo {
                Tipo::Numero(d) if !vazio(limpo) => {
                    let v = valor(limpo, *d).map_or(0.0, |x| x.0);
                    match &formato {
                        Some(f) => p.write_number_with_format(l, col, v, f),
                        None => p.write_number(l, col, v),
                    }
                }
                Tipo::Data(o) if !vazio(limpo) => match data(limpo, *o, &m) {
                    Some(d) => p.write_datetime_with_format(l, col, d, formato.as_ref().unwrap()),
                    None => p.write_string(l, col, t),
                },
                _ => p.write_string(l, col, t),
            }
            .map_err(falha)?;
        }
    }
    p.set_autofit_max_width(420);
    p.autofit();
    if tipos.contains(&Tipo::Texto) && corpo.iter().flatten().any(|c| c.trim().bytes().filter(u8::is_ascii_digit).count() > 15 || c.starts_with('0') && c.len() > 1 && c.bytes().all(|b| b.is_ascii_digit())) {
        avisos.push("Códigos longos ou com zero à esquerda ficaram como texto, para nenhum algarismo se perder.".to_string());
    }
    Ok((w.save_to_buffer().map_err(falha)?, avisos))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn tipo(v: &[&str], s: u8) -> Tipo {
        tipo_da_coluna(v.iter().copied(), s, &moldes())
    }

    #[test]
    fn reconhece_tipos_sem_estragar_codigos() {
        assert_eq!(tipo(&["1.234,56", "0,90"], b';'), Tipo::Numero(','));
        assert_eq!(tipo(&["1,234.56", "0.90"], b','), Tipo::Numero('.'));
        assert_eq!(tipo(&["1.234"], b';'), Tipo::Ambiguo);
        assert_eq!(tipo(&["18.5", "3.25"], b';'), Tipo::Numero('.'));
        assert_eq!(tipo(&["01310", "20040"], b';'), Tipo::Texto);
        assert_eq!(tipo(&["12345678901234567"], b';'), Tipo::Texto);
        assert_eq!(tipo(&["529.982.247-25"], b';'), Tipo::Texto);
        assert_eq!(tipo(&["=1+1"], b';'), Tipo::Texto);
        assert_eq!(tipo(&["31/12/2025", "01/02/2026"], b','), Tipo::Data('d'));
        assert_eq!(tipo(&["01/02/2026"], b','), Tipo::Texto);
        assert_eq!(tipo(&["31/02/2026"], b';'), Tipo::Texto);
        assert_eq!(tipo(&["2026-12-22 10:30"], b','), Tipo::Data('a'));
        assert_eq!(valor("-1.234,5", ','), Some((-1234.5, 1, true)));
    }

    #[test]
    fn acha_separador() {
        assert_eq!(achar_separador("a;b;c\n1,5;2,5;x\n2,5;3,5;y"), b';');
        assert_eq!(achar_separador("a,b\n\"x; y\",2"), b',');
        assert_eq!(achar_separador("a\tb\n1,2\t3"), b'\t');
    }

    #[test]
    fn numeros_com_15_algarismos() {
        assert_eq!(numero(0.1 + 0.2, ','), "0,3");
        assert_eq!(numero(1234567.0, ','), "1234567");
        assert_eq!(numero(-2.5, '.'), "-2.5");
    }
}
