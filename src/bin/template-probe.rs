use rust_angular::parse_text_template;
use std::{error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let path = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: template-probe <component.html>")?,
    );
    let template = fs::read_to_string(path)?;
    println!("{}", compile(&template)?);
    Ok(())
}

fn compile(template: &str) -> Result<String, Box<dyn Error + Send + Sync>> {
    let parsed = parse_text_template(template)?;
    let class = serde_json::to_string(parsed.class)?;
    let prefix = serde_json::to_string(parsed.prefix)?;
    let expression = parsed.expression;
    let suffix = serde_json::to_string(parsed.suffix)?;
    Ok(format!(
        r#"export function mount(component, host) {{
  const element = document.createElement("div");
  element.className = {class};
  const text = document.createTextNode("");
  element.append(text);
  function update() {{
    const value = component.{expression};
    text.data = {prefix} + (value == null ? "" : String(value)) + {suffix};
  }}
  update();
  host.append(element);
  return update;
}}"#
    ))
}
