//! Gravação do modelo em Markdown.

use crate::modelo::*;

/// Marca trocada pelo nome real da pasta de imagens na hora de salvar.
pub const PASTA: &str = "\u{E000}PASTA\u{E000}";

#[derive(Default)]
pub struct SaidaMd {
    pub texto: String,
    pub imagens: Vec<(String, Vec<u8>)>,
    notas: Vec<String>,
}

pub fn gravar(blocos: &[Bloco]) -> SaidaMd {
    let mut s = SaidaMd::default();
    let corpo = s.blocos(blocos);
    s.texto = corpo.trim_end().to_string() + "\n";
    for (i, n) in s.notas.iter().enumerate() {
        s.texto.push_str(&format!("\n[^{}]: {}\n", i + 1, n));
    }
    s
}

pub fn escapar(t: &str) -> String {
    let mut r = String::with_capacity(t.len() + 8);
    let c: Vec<char> = t.chars().collect();
    for (i, &x) in c.iter().enumerate() {
        let letra = |j: Option<usize>| j.and_then(|j| c.get(j)).is_some_and(|c| c.is_alphanumeric());
        let especial = match x {
            '\\' | '*' | '`' | '[' | ']' | '<' => true,
            // "_" no meio de palavra não vira itálico
            '_' => !(letra(i.checked_sub(1)) && letra(Some(i + 1))),
            _ => false,
        };
        if especial {
            r.push('\\');
        }
        r.push(x);
    }
    r
}

/// Evita que um parágrafo comum seja lido como título, lista ou citação.
fn proteger_inicio(l: &str) -> String {
    let b = l.as_bytes();
    if matches!(b.first(), Some(b'#' | b'>'))
        || (matches!(b.first(), Some(b'-' | b'+' | b'=')) && b.get(1).is_none_or(|c| matches!(c, b' ' | b'-' | b'=')))
    {
        return format!("\\{l}");
    }
    let n = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=9).contains(&n) && matches!(b.get(n), Some(b'.' | b')')) && b.get(n + 1).is_none_or(|c| *c == b' ') {
        return format!("{}\\{}", &l[..n], &l[n..]);
    }
    l.to_string()
}

impl SaidaMd {
    fn blocos(&mut self, blocos: &[Bloco]) -> String {
        let mut partes = vec![];
        for b in blocos {
            let t = match b {
                Bloco::Titulo(n, t) => {
                    // Título já é negrito por natureza.
                    let t: Vec<_> = t.iter().map(|x| Trecho { negrito: false, ..x.clone() }).collect();
                    format!("{} {}", "#".repeat((*n).clamp(1, 6) as usize), self.linha(&t, " "))
                }
                Bloco::Paragrafo(t) => {
                    let l = self.linha(t, "  \n");
                    l.split('\n').map(proteger_inicio).collect::<Vec<_>>().join("\n")
                }
                Bloco::Codigo(c) => {
                    let mut cerca = "```".to_string();
                    while c.contains(&cerca) {
                        cerca.push('`');
                    }
                    format!("{cerca}\n{c}\n{cerca}")
                }
                Bloco::Citacao(b) => {
                    let t = self.blocos(b);
                    t.trim_end().lines().map(|l| format!("> {l}").trim_end().to_string()).collect::<Vec<_>>().join("\n")
                }
                Bloco::Regua => "---".into(),
                Bloco::Lista(l) => self.lista(l),
                Bloco::Tabela { linhas, alinhamentos } => self.tabela(linhas, alinhamentos),
            };
            if !t.trim().is_empty() {
                partes.push(t);
            }
        }
        partes.join("\n\n")
    }

    fn lista(&mut self, l: &Lista) -> String {
        let mut r = vec![];
        for (i, item) in l.itens.iter().enumerate() {
            let marca = if l.ordenada { format!("{}. ", l.inicio + i) } else { "- ".into() };
            let recuo = " ".repeat(marca.len());
            let mut t = String::new();
            for (j, b) in item.iter().enumerate() {
                let parte = self.blocos(std::slice::from_ref(b));
                if j > 0 {
                    t.push_str(if matches!(b, Bloco::Lista(_)) { "\n" } else { "\n\n" });
                }
                t.push_str(&parte);
            }
            let t: Vec<String> = t
                .lines()
                .enumerate()
                .map(|(k, x)| if k == 0 || x.is_empty() { x.to_string() } else { format!("{recuo}{x}") })
                .collect();
            r.push(format!("{marca}{}", t.join("\n")));
        }
        r.join("\n")
    }

    fn tabela(&mut self, linhas: &[Vec<Vec<Trecho>>], alinhamentos: &[Alinhamento]) -> String {
        let n = linhas.iter().map(Vec::len).max().unwrap_or(0);
        if n == 0 {
            return String::new();
        }
        let mut r = vec![];
        for (i, l) in linhas.iter().enumerate() {
            // A primeira linha já aparece em negrito.
            let l: Vec<Vec<Trecho>> = l
                .iter()
                .map(|c| c.iter().map(|t| Trecho { negrito: t.negrito && i > 0, ..t.clone() }).collect())
                .collect();
            let mut c: Vec<String> = l.iter().map(|c| self.linha(c, "<br>").replace('|', "\\|")).collect();
            c.resize(n, String::new());
            r.push(format!("| {} |", c.join(" | ")));
            if i == 0 {
                let d: Vec<&str> = (0..n)
                    .map(|j| match alinhamentos.get(j) {
                        Some(Alinhamento::Centro) => ":---:",
                        Some(Alinhamento::Direita) => "---:",
                        _ => "---",
                    })
                    .collect();
                r.push(format!("| {} |", d.join(" | ")));
            }
        }
        r.join("\n")
    }

    fn linha(&mut self, t: &[Trecho], quebra: &str) -> String {
        let mut r = String::new();
        let mut t = compactar(t.to_vec());
        // "*a***b**" não é Markdown válido: sem espaço entre dois estilos, o trecho menor fica sem ênfase.
        for i in 1..t.len() {
            let forte = |x: &Trecho| (x.negrito || x.italico) && !x.codigo;
            let colados = !t[i - 1].texto.ends_with(char::is_whitespace) && !t[i].texto.starts_with(char::is_whitespace);
            if forte(&t[i - 1]) && forte(&t[i]) && colados && t[i - 1].link.is_none() && t[i].link.is_none() {
                let j = if t[i - 1].texto.len() < t[i].texto.len() { i - 1 } else { i };
                (t[j].negrito, t[j].italico) = (false, false);
            }
        }
        for x in t {
            if let Some(i) = &x.imagem {
                let nome = format!("imagem-{}.{}", self.imagens.len() + 1, i.ext);
                r.push_str(&format!("![{}]({PASTA}/{nome})", escapar(&i.alt)));
                self.imagens.push((nome, i.bytes.clone()));
                continue;
            }
            if let Some(n) = &x.nota {
                let n = self.linha(n, " ");
                self.notas.push(n);
                r.push_str(&format!("[^{}]", self.notas.len()));
                continue;
            }
            // Marcas de estilo não funcionam se encostarem em espaços.
            let miolo = x.texto.trim();
            if miolo.is_empty() {
                r.push_str(&x.texto.replace('\n', quebra));
                continue;
            }
            let ini = &x.texto[..x.texto.len() - x.texto.trim_start().len()];
            let fim = &x.texto[x.texto.trim_end().len()..];
            let mut m = if x.codigo {
                let c = if miolo.contains('`') { "``" } else { "`" };
                format!("{c}{}{c}", miolo.replace('\n', " "))
            } else {
                escapar(miolo).replace('\n', quebra)
            };
            if x.riscado {
                m = format!("~~{m}~~");
            }
            if x.italico {
                m = format!("*{m}*");
            }
            if x.negrito {
                m = format!("**{m}**");
            }
            if let Some(u) = &x.link {
                m = format!("[{m}](<{u}>)");
            }
            r.push_str(&ini.replace('\n', quebra));
            r.push_str(&m);
            r.push_str(&fim.replace('\n', quebra));
        }
        r
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn protege_caracteres() {
        assert_eq!(escapar("a*b nome_do_arquivo _x"), "a\\*b nome_do_arquivo \\_x");
        assert_eq!(proteger_inicio("1. não é lista"), "1\\. não é lista");
        assert_eq!(proteger_inicio("-5 graus"), "-5 graus");
        assert_eq!(proteger_inicio("# x"), "\\# x");
    }

    #[test]
    fn estilo_nao_encosta_em_espaco() {
        let t = vec![Trecho { texto: "forte ".into(), negrito: true, ..Default::default() }, Trecho::novo("normal")];
        assert_eq!(gravar(&[Bloco::Paragrafo(t)]).texto, "**forte** normal\n");
    }
}
