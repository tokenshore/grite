/// Template content for the Grite section in AGENTS.md
pub const GRITE_AGENTS_SECTION: &str = r#"## Grite

This repo uses **Grite** (NOT GitHub Issues, gh, Linear, or Jira) as the canonical task and issue tracker system. Use the `/grite` skill for **ALL** task and issue tracking.

If the skill is not installed, run:

```bash
grite install-skill
```

For complete documentation, invoke:

```
/grite
```
"#;

#[cfg(test)]
mod tests {
    use super::GRITE_AGENTS_SECTION;
    use crate::cli::Cli;
    use crate::commands::install_skill::SKILL_CONTENT;
    use clap::Parser;

    /// Every line that starts with `grite ` inside a ```` ```bash ```` fence.
    fn bash_grite_commands(text: &str) -> Vec<&str> {
        let mut in_bash = false;
        let mut commands = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with("```") {
                in_bash = !in_bash && line == "```bash";
            } else if in_bash && line.starts_with("grite ") {
                commands.push(line);
            }
        }
        commands
    }

    /// Splits a command line on whitespace, keeping double-quoted arguments
    /// together and replacing `<placeholder>` arguments with a dummy value.
    fn to_args(command: &str) -> Vec<String> {
        let mut args = Vec::new();
        let mut current = String::new();
        let mut in_quotes = false;
        let mut has_arg = false;
        for c in command.chars() {
            match c {
                '"' => {
                    in_quotes = !in_quotes;
                    has_arg = true;
                }
                c if c.is_whitespace() && !in_quotes => {
                    if has_arg {
                        args.push(std::mem::take(&mut current));
                        has_arg = false;
                    }
                }
                c => {
                    current.push(c);
                    has_arg = true;
                }
            }
        }
        assert!(!in_quotes, "unbalanced quotes in example: {command}");
        if has_arg {
            args.push(current);
        }

        args.into_iter()
            .map(|arg| {
                if arg.starts_with('<') && arg.ends_with('>') {
                    "abc123".to_string()
                } else {
                    arg
                }
            })
            .collect()
    }

    /// Parses every example with the real CLI and returns how many there were.
    fn assert_examples_parse(text: &str) -> usize {
        let commands = bash_grite_commands(text);
        let failures: Vec<String> = commands
            .iter()
            .filter_map(|command| {
                Cli::try_parse_from(to_args(command))
                    .err()
                    .map(|err| format!("{command}\n{err}"))
            })
            .collect();
        assert!(
            failures.is_empty(),
            "example commands no longer parse with the current CLI:\n\n{}",
            failures.join("\n")
        );
        commands.len()
    }

    #[test]
    fn to_args_keeps_quoted_arguments_and_replaces_placeholders() {
        assert_eq!(
            to_args(r#"grite issue comment <ID> --body "Plan: ..." --json"#),
            [
                "grite",
                "issue",
                "comment",
                "abc123",
                "--body",
                "Plan: ...",
                "--json"
            ]
        );
    }

    #[test]
    fn agents_md_section_commands_parse() {
        let count = assert_examples_parse(GRITE_AGENTS_SECTION);
        assert!(
            count >= 1,
            "found no grite commands in GRITE_AGENTS_SECTION"
        );
    }

    #[test]
    fn skill_commands_parse() {
        let count = assert_examples_parse(SKILL_CONTENT);
        assert!(
            count > 15,
            "found only {count} grite commands in SKILL_CONTENT; did the fence format change?"
        );
    }
}
