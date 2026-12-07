use regex::Regex;

pub struct TextTemplate<'a> {
    pub class: &'a str,
    pub prefix: &'a str,
    pub expression: &'a str,
    pub suffix: &'a str,
}

pub fn parse_text_template(
    template: &str,
) -> Result<TextTemplate<'_>, Box<dyn std::error::Error + Send + Sync>> {
    // Restrict this experiment to a static div with one text interpolation.
    let shape = Regex::new(
        r#"(?s)^\s*<div(?: class="([a-zA-Z0-9_ -]*)")?>([^<>{}]*)\{\{([^{}]+)\}\}([^<>{}]*)</div>\s*$"#,
    )?;
    let parts = shape
        .captures(template)
        .ok_or("unsupported template structure")?;
    let expression = parts[3].trim();
    let expression_shape =
        Regex::new(r"^[a-zA-Z_$][a-zA-Z0-9_$]*(?:\(\))?(?:\.[a-zA-Z_$][a-zA-Z0-9_$]*)*$")?;
    if !expression_shape.is_match(expression) {
        return Err("unsupported interpolation expression".into());
    }

    Ok(TextTemplate {
        class: parts.get(1).map_or("", |value| value.as_str()),
        prefix: parts.get(2).unwrap().as_str(),
        expression: parts.get(3).unwrap().as_str().trim(),
        suffix: parts.get(4).unwrap().as_str(),
    })
}
