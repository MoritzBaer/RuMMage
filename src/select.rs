use std::io::Write;

use crate::{Error, Result};

/// Shows information relevant to make a choice among multiple objects of a type.
pub trait Selectable {
    /// Display information about [`self`] in a concise way condusive to
    /// selecting between multiple instances of the same type.
    fn display_info(&self) -> String;
}

/// Open a prompt allowing the user to select one of the [`choices`], or abort the selection.
///
/// Panics for empty inputs.
pub fn prompt<T: Selectable>(choices: &[T]) -> Result<Option<&T>> {
    let selection_len = (choices.len().ilog10()
        + (if choices.len().is_multiple_of(10) {
            0
        } else {
            1
        })) as usize;
    for (i, choice) in choices.iter().enumerate() {
        let mut first = true;
        let mut line_count = 0;
        // TODO: Implement proper breaking eventually (respect word boundaries etc.)
        for line in choice
            .display_info()
            .split("\n")
            .flat_map(|line| line.as_bytes().chunks(120).map(str::from_utf8))
        {
            let line =
                line.expect("The string begins UTF-8 encoded, it should end up so after chunking");
            if first {
                println!("[{i:selection_len$}] {line}");
            } else {
                println!("{:padding$}{line}", "", padding = selection_len + 3);
            }
            first = false;
            line_count += 1;
        }
        if line_count > 1 {
            println!()
        }
    }

    print!("\n\nSelect [<n>] (default: 0), or [c]ancel?\n> ");
    std::io::stdout().flush()?;
    let mut buf = String::new();
    std::io::stdin().read_line(&mut buf)?;

    let buf = buf.trim();
    if buf == "c" {
        println!("Aborted.");
        return Ok(None);
    }

    let selection: usize = if buf.is_empty() {
        0
    } else {
        buf.trim()
            .parse()
            .map_err(|e| Error::Argument(format!("Selection is not an integer: {e}")))?
    };

    if selection >= choices.len() {
        return Err(Error::Argument(format!(
            "Selected project {selection} exceeds list maximum of {}",
            choices.len()
        )));
    }
    Ok(Some(&choices[selection]))
}
