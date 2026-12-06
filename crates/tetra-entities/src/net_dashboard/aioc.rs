//! Persist `[aioc]` dashboard edits into the live config file.

use tetra_config::bluestation::AiocRuntimeOverride;

/// Rewrite (or insert) the `[aioc]` section in the live config file.
pub fn write_aioc_to_toml(config_path: &str, ov: &AiocRuntimeOverride) -> std::io::Result<()> {
    let text = std::fs::read_to_string(config_path)?;
    let section = format!(
        "[aioc]\n\
         enabled = {}\n\
         mode = \"{}\"\n\
         ptt_method = \"{}\"\n\
         cos_source = \"{}\"\n\
         alsa_device = \"{}\"\n\
         parallel_with_tetra = {}\n\
         bridge_tetra_local = {}\n\
         bridge_analog_to_tetra = {}\n\
         bridge_tetra_to_analog = {}\n\
         bridge_local_only = {}\n\
         bridge_issi = {}\n\
         bridge_gssi = {}\n\
         hangtime_ms = {}\n\
         beacon_enabled = {}\n\
         beacon_interval_secs = {}\n\
         beacon_text = \"{}\"\n\
         tail_test_interval_secs = {}\n\
         tail_test_tx_ms = {}\n\
         tail_listen_ms = {}\n\
         radio_profile = \"{}\"\n\
         codeplug_tty = \"{}\"\n\
         codeplug_image_path = \"{}\"\n\
         rf_host = \"{}\"\n\
         rf_http_port = {}\n\
         rf_rigctl_port = {}\n\
         rf_usrp_port = {}\n\
         rf_build_profile = \"{}\"\n\
         rf_stock_firmware_path = \"{}\"\n\
         rf_backup_dir = \"{}\"\n",
        ov.enabled,
        ov.mode,
        ov.ptt_method,
        ov.cos_source,
        ov.alsa_device.replace('"', ""),
        ov.parallel_with_tetra,
        ov.bridge_tetra_local,
        ov.bridge_analog_to_tetra,
        ov.bridge_tetra_to_analog,
        ov.bridge_local_only,
        ov.bridge_issi,
        ov.bridge_gssi,
        ov.hangtime_ms,
        ov.beacon_enabled,
        ov.beacon_interval_secs,
        ov.beacon_text.replace('"', ""),
        ov.tail_test_interval_secs,
        ov.tail_test_tx_ms,
        ov.tail_listen_ms,
        ov.radio_profile.replace('"', ""),
        ov.codeplug_tty.replace('"', ""),
        ov.codeplug_image_path.replace('"', ""),
        ov.rf_host.replace('"', ""),
        ov.rf_http_port,
        ov.rf_rigctl_port,
        ov.rf_usrp_port,
        ov.rf_build_profile.replace('"', ""),
        ov.rf_stock_firmware_path.replace('"', ""),
        ov.rf_backup_dir.replace('"', "")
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
        let path = std::env::temp_dir().join("fs_aioc_test_write_full.toml");
        std::fs::write(&path, "[cell]\nfoo = 1\n").unwrap();
        let mut ov = AiocRuntimeOverride::default();
        ov.enabled = true;
        ov.mode = "parrot".into();
        ov.beacon_text = "VVV DE FLOW".into();
        ov.radio_profile = "baofeng_uv5r".into();
        write_aioc_to_toml(path.to_str().unwrap(), &ov).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("mode = \"parrot\""));
        assert!(text.contains("beacon_text = \"VVV DE FLOW\""));
        assert!(text.contains("radio_profile = \"baofeng_uv5r\""));
        assert!(text.contains("[cell]"));
        let _ = std::fs::remove_file(&path);
    }
}
