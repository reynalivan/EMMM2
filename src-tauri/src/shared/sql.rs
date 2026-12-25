/// Escapes SQL `LIKE` wildcard characters (`\`, `%`, `_`) for use with `ESCAPE '\'`.
pub fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
