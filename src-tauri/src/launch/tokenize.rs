//! Splitting a command line the user typed into its program and arguments,
//! with shell-like quoting: for custom tools, the editor and the terminal.

/// Why a command line has no words to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsplittable {
    /// A quote, the one given, is never closed.
    Unclosed(char),
    /// There is nothing but whitespace.
    Empty,
}

/// Splits `line` into words at unquoted whitespace.
///
/// Single and double quotes group text, and a pair of them makes a word
/// even when empty. A backslash keeps the next character as it is outside
/// quotes and inside double quotes; inside single quotes, and at the very
/// end, it is an ordinary character.
pub fn split(line: &str) -> Result<Vec<String>, Unsplittable> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars();

    while let Some(character) = chars.next() {
        match (quote, character) {
            (Some(open), character) if character == open => quote = None,
            (None | Some('"'), '\\') => word
                .get_or_insert_default()
                .push(chars.next().unwrap_or('\\')),
            (Some(_), character) => word.get_or_insert_default().push(character),
            (None, '"' | '\'') => {
                quote = Some(character);
                word.get_or_insert_default();
            }
            (None, character) if character.is_whitespace() => words.extend(word.take()),
            (None, character) => word.get_or_insert_default().push(character),
        }
    }

    if let Some(open) = quote {
        return Err(Unsplittable::Unclosed(open));
    }

    words.extend(word);

    if words.is_empty() {
        return Err(Unsplittable::Empty);
    }

    Ok(words)
}

#[cfg(test)]
mod tests;
