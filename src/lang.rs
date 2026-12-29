use std::collections::HashSet;
use std::sync::OnceLock;

pub fn has_portuguese_accents(text: &str) -> bool {
    if text.is_ascii() {
        return false;
    }
    text.chars().any(|c| {
        matches!(
            c,
            'ã' | 'õ'
                | 'ç'
                | 'á'
                | 'é'
                | 'í'
                | 'ó'
                | 'ú'
                | 'à'
                | 'â'
                | 'ê'
                | 'ô'
                | 'Ã'
                | 'Õ'
                | 'Ç'
                | 'Á'
                | 'É'
                | 'Í'
                | 'Ó'
                | 'Ú'
                | 'À'
                | 'Â'
                | 'Ê'
                | 'Ô'
        )
    })
}

#[inline]
fn is_word_char(c: char) -> bool {
    c.is_alphabetic() || c == '_' || matches!(c, '\u{00C0}'..='\u{00FF}')
}

fn pt_word_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| PT_WORDS.iter().copied().collect())
}

fn comment_pt_word_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| COMMENT_PT_WORDS.iter().copied().collect())
}

fn contains_word_in_set(text: &str, words: &HashSet<&'static str>, check_hyphenated: bool) -> bool {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut ascii_buf = [0u8; 64];

    while i < len {
        // Fast-skip ASCII non-word bytes
        let b = bytes[i];
        if b < 0x80 {
            if !(b.is_ascii_alphabetic() || b == b'_') {
                i += 1;
                continue;
            }
        } else {
            let ch = text[i..].chars().next().unwrap();
            if !is_word_char(ch) {
                i += ch.len_utf8();
                continue;
            }
        }

        let start = i;
        let mut is_all_ascii = true;
        while i < len {
            let b = bytes[i];
            if b < 0x80 {
                if b.is_ascii_alphabetic() || b == b'_' {
                    i += 1;
                } else {
                    break;
                }
            } else {
                let ch = text[i..].chars().next().unwrap();
                if is_word_char(ch) {
                    is_all_ascii = false;
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
        }

        let raw = &text[start..i];
        let matched = if is_all_ascii {
            if raw.len() >= 2 && raw.len() <= ascii_buf.len() {
                for (dst, &src_b) in ascii_buf[..raw.len()].iter_mut().zip(raw.as_bytes()) {
                    *dst = src_b.to_ascii_lowercase();
                }
                let lower = std::str::from_utf8(&ascii_buf[..raw.len()]).unwrap();
                if words.contains(lower) {
                    true
                } else if check_hyphenated && lower == "palavra" && bytes.get(i) == Some(&b'-') {
                    // Preserve matching for "palavra-passe" in PT_WORDS
                    let rest = &text[i + 1..];
                    rest.len() >= 5
                        && rest.as_bytes()[..5].eq_ignore_ascii_case(b"passe")
                        && rest[5..].chars().next().is_none_or(|c| !is_word_char(c))
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            let lower = raw.to_lowercase();
            words.contains(lower.as_str())
        };

        if matched {
            return true;
        }
    }

    false
}

const PT_WORDS: &[&str] = &[
    "não",
    "nao",
    "são",
    "sao",
    "está",
    "esta",
    "estão",
    "estao",
    "também",
    "tambem",
    "já",
    "ja",
    "só",
    "so",
    "você",
    "voce",
    "porque",
    "quando",
    "onde",
    "entre",
    "sobre",
    "depois",
    "antes",
    "sempre",
    "nunca",
    "todos",
    "todas",
    "todo",
    "toda",
    "outro",
    "outra",
    "outros",
    "outras",
    "algum",
    "alguma",
    "nenhum",
    "nenhuma",
    "este",
    "estes",
    "estas",
    "isto",
    "isso",
    "aquele",
    "aquela",
    "aqui",
    "ali",
    "agora",
    "ainda",
    "mesmo",
    "para",
    "pela",
    "pelo",
    "pelas",
    "pelos",
    "com",
    "sem",
    "numa",
    "num",
    "uma",
    "umas",
    "uns",
    "mas",
    "mais",
    "menos",
    "muito",
    "muita",
    "pouco",
    "pouca",
    "erro",
    "falha",
    "aviso",
    "atencao",
    "atenção",
    "carregar",
    "guardar",
    "apagar",
    "eliminar",
    "fechar",
    "abrir",
    "movimento",
    "movimentos",
    "despesa",
    "despesas",
    "receita",
    "receitas",
    "rendimento",
    "rendimentos",
    "emprestimo",
    "empréstimo",
    "prestacao",
    "prestação",
    "prestacoes",
    "prestações",
    "conta",
    "saldo",
    "dados",
    "ficheiro",
    "extrato",
    "categoria",
    "membro",
    "meses",
    "ano",
    "dia",
    "definicoes",
    "definições",
    "utilizador",
    "palavra-passe",
    "copia",
    "cópia",
    "seguranca",
    "segurança",
    "tentativa",
    "tentativas",
    "incorreto",
    "obrigatório",
    "obrigatorio",
    "opcional",
];

const COMMENT_PT_WORDS: &[&str] = &[
    "não",
    "nao",
    "são",
    "sao",
    "está",
    "estão",
    "também",
    "tambem",
    "já",
    "só",
    "você",
    "porque",
    "quando",
    "onde",
    "entre",
    "depois",
    "antes",
    "sempre",
    "nunca",
    "todos",
    "todas",
    "outro",
    "outra",
    "nenhum",
    "nenhuma",
    "este",
    "estes",
    "estas",
    "isto",
    "isso",
    "para",
    "pela",
    "pelo",
    "sem",
    "uma",
    "umas",
    "muito",
    "muita",
    "pouco",
    "pouca",
    "erro",
    "falha",
    "aviso",
    "carregar",
    "guardar",
    "apagar",
    "eliminar",
    "fechar",
    "abrir",
    "despesa",
    "despesas",
    "empréstimo",
    "emprestimo",
    "ficheiro",
    "utilizador",
    "definições",
    "definicoes",
    "inglês",
    "ingles",
    "traduzir",
    "tradução",
    "traducao",
    "comentário",
    "comentario",
];

pub fn looks_portuguese(text: &str, for_comment: bool) -> bool {
    if has_portuguese_accents(text) {
        return true;
    }
    if for_comment {
        contains_word_in_set(text, comment_pt_word_set(), false)
    } else {
        contains_word_in_set(text, pt_word_set(), true)
    }
}

pub fn matches_expected_language(text: &str, expected: &str, for_comment: bool) -> bool {
    match expected.trim().to_ascii_lowercase().as_str() {
        "en" | "english" => !looks_portuguese(text, for_comment),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_portuguese_accents_and_words() {
        assert!(has_portuguese_accents("Não encontrado"));
        assert!(!has_portuguese_accents("Not found"));
        assert!(looks_portuguese("Erro ao carregar dados", false));
        assert!(looks_portuguese("isto nao esta em ingles", true));
        assert!(looks_portuguese("Invalid palavra-passe", false));
        assert!(!looks_portuguese("Load entries from the store", true));
        assert!(!looks_portuguese("parse comma separated values", false));
    }
}
