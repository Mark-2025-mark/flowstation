//! Persist `[aioc]` dashboard edits into the live config file.

use tetra_config::bluestation::AiocRuntimeOverride;

/// Rewrite (or insert) the `[aioc]` section in the live config file.
pub fn write_aioc_to_toml(config_path: &str, ov: &AiocRuntimeOverride) -> std::io::Result<()> {
    let text = std::fs::read_to_string(config_path)?;
    let section = format!(
        "[aioc]\n\
         enabled = {}\n\
         mode = \"{}\"\n\
         parallel_with_tetra = {}\n\
         bridge_tetra_local = {}\n\
         bridge_analog_to_tetra = {}\n\
         bridge_tetra_to_analog = {}\n\
         bridge_local_only = {}\n\
         bridge_issi = {}\n\
         bridge_gssi = {}\n\
         hangtime_ms = {}\n",
        ov.enabled,
        ov.mode,
        ov.parallel_with_tetra,
        ov.bridge_tetra_local,
        ov.bridge_analog_to_tetra,
        ov.bridge_tetra_to_analog,
        ov.bridge_local_only,
        ov.bridge_issi,
        ov.bridge_gssi,
        ov.hangtime_ms
    );
    let new_text = replace_or_append_section(&text, "[aioc]", &section);
    std::fs::write(config_path, new_text)
}

fn replace_or_append_section(src: &str, header: &str, section: &str) -> String {
    let mut out = String::new();
    let mut lines = src.lines().peekable();
    let mut replaced = false;
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.starts_with(header) {
            replaced = true;
            out.push_str(section);
            if !section.ends_with('\n') {
                out.push('\n');
            }
            // Skip until next [section] or EOF.
            while let Some(next) = lines.peek() {
                let t = next.trim();
                if t.starts_with('[') && t.ends_with(']') && !t.starts_with(header) {
                    break;
                }
                lines.next();
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !replaced {
        if !out.ends_with('\n') && !out.is_empty() {
            out.push('\n');
        }
        out.push('\n');
        out.push_str(section);
        if !section.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_aioc_section() {
        let path = std::env::temp_dir().join("fs_aioc_test_write.toml");
        std::fs::write(&path, "[cell]\nfoo = 1\n").unwrap();
        let ov = AiocRuntimeOverride {
            enabled: true,
            mode: "bridge".into(),
            parallel_with_tetra: true,
            bridge_tetra_local: true,
            bridge_analog_to_tetra: true,
            bridge_tetra_to_analog: true,
            bridge_local_only: true,
            bridge_issi: 900_001,
            bridge_gssi: 9001,
            hangtime_ms: 1000,
        };
        write_aioc_to_toml(path.to_str().unwrap(), &ov).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("bridge_tetra_local = true"));
        assert!(text.contains("bridge_gssi = 9001"));
        assert!(text.contains("[cell]"));
        let _ = std::fs::remove_file(&path);
    }
}
