use regex::Regex;
use std::sync::OnceLock;

pub fn has_portuguese_accents(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[ãõçáéíóúàâêôÃÕÇÁÉÍÓÚÀÂÊÔ]").unwrap())
        .is_match(text)
}

fn is_word_char(c: char) -> bool {
    c.is_alphabetic() || c == '_' || matches!(c, '\u{00C0}'..='\u{00FF}')
}

fn contains_word(text: &str, words: &[&str]) -> bool {
    let lower = text.to_lowercase();
    for word in words {
        let mut start = 0;
        while let Some(pos) = lower[start..].find(word) {
            let abs = start + pos;
            let end = abs + word.len();
            let before_ok = lower[..abs]
                .chars()
                .next_back()
                .is_none_or(|c| !is_word_char(c));
            let after_ok = lower[end..].chars().next().is_none_or(|c| !is_word_char(c));
            if before_ok && after_ok {
                return true;
            }
            start = end;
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
    contains_word(
        text,
        if for_comment {
            COMMENT_PT_WORDS
        } else {
            PT_WORDS
        },
    )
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
        assert!(!looks_portuguese("Load entries from the store", true));
        assert!(!looks_portuguese("parse comma separated values", false));
    }
}
