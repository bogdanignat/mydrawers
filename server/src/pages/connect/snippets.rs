//! What users paste in their apps. The address is an origin and a fixed path, and a token has only
//! URL-safe characters, so neither needs escaping.

/// Stands for the token where it is not known.
pub const PLACEHOLDER: &str = "YOUR_TOKEN";

/// For a file that the shell reads, so that the token does not stay in the history of the commands.
pub fn token_variable(token: &str) -> String {
    format!(r#"export MYDRAWERS_TOKEN="{token}""#)
}

/// Claude Code itself replaces the variable; the single quotes keep the shell from doing it.
pub fn claude_code(endpoint: &str) -> String {
    format!(
        r#"claude mcp add --transport http --scope user mydrawers "{endpoint}" --header 'Authorization: Bearer ${{MYDRAWERS_TOKEN}}'"#
    )
}

pub fn claude_code_with_sign_in(endpoint: &str) -> String {
    format!(r#"claude mcp add --transport http --scope user mydrawers "{endpoint}""#)
}

pub fn cursor(endpoint: &str, token: &str) -> String {
    format!(
        r#"{{
  "mcpServers": {{
    "mydrawers": {{
      "url": "{endpoint}",
      "headers": {{
        "Authorization": "Bearer {token}"
      }}
    }}
  }}
}}"#
    )
}

/// Docker takes the token from its own environment, so it is not in the list of processes.
pub fn stdio(token: &str) -> String {
    format!(
        r#"{{
  "mcpServers": {{
    "mydrawers": {{
      "type": "stdio",
      "command": "docker",
      "args": ["exec", "-i", "-e", "MYDRAWERS_TOKEN", "mydrawers-mydrawers-1", "mydrawers", "mcp"],
      "env": {{
        "MYDRAWERS_TOKEN": "{token}"
      }}
    }}
  }}
}}"#
    )
}
