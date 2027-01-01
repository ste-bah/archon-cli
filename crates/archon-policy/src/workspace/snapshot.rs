//! Only hashes and field names leave this module. Never persist command lines,
//! arguments, URLs, environment values or credentials in approval records.
use super::{Fields, digest};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};

pub(super) fn text(path: &Path) -> io::Result<Option<String>> {
    match fs::metadata(path) {
        Ok(m) if m.is_file() => fs::read_to_string(path).map(Some),
        Ok(_) => Err(io::Error::other("Expected a regular settings file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn parse_json(raw: &str) -> io::Result<Json> {
    serde_json::from_str(raw).map_err(|_| io::Error::other("Invalid JSON in project settings"))
}

fn parse_toml(raw: &str) -> io::Result<toml::Value> {
    toml::from_str(raw).map_err(|_| io::Error::other("Invalid TOML in project settings"))
}

fn select(out: &mut Fields, prefix: &str, value: &toml::Value, keys: &[&str]) {
    for key in keys {
        if let Some(v) = key.split('.').try_fold(value, |v, part| v.get(part)) {
            out.insert(format!("{prefix}/{key}"), digest(v.to_string()));
        }
    }
}

pub(super) fn config(out: &mut Fields, file: &str, value: &toml::Value) {
    select(
        out,
        &format!("config/{file}"),
        value,
        &[
            "api.base_url",
            "api.auth",
            "llm.provider",
            "llm.provider_environment",
            "llm.openai",
            "llm.bedrock",
            "llm.vertex",
            "llm.local",
            "providers",
        ],
    );
}

pub(super) fn docs(raw: &str) -> io::Result<Fields> {
    let value = parse_toml(raw)?;
    let mut out = Fields::new();
    select(
        &mut out,
        "docs/.archon/policy.toml",
        &value,
        &[
            "policy.docs.pdf.marker_python",
            "policy.docs.pdf.marker_sidecar",
            "policy.docs.pdf.marker_url",
            "policy.docs.pdf.pdf_native_python",
            "policy.docs.pdf.pdf_native_script",
            "policy.video.acquire.external_downloader_bin",
            "policy.network.allow_cloud_vlm",
            "policy.workers.vlm",
        ],
    );
    for section in ["vlm", "policy.docs.vlm"] {
        for field in [
            "enabled",
            "mode",
            "provider",
            "allow_cloud",
            "require_user_confirmation_for_cloud",
            "openai_compat.endpoint",
            "openai_compat.api_key_env",
            "gemini.endpoint_base",
            "gemini.api_key_env",
            "anthropic.api_key_env",
            "ollama.endpoint",
        ] {
            select(
                &mut out,
                "docs/.archon/policy.toml",
                &value,
                &[&format!("{section}.{field}")],
            );
        }
    }
    Ok(out)
}

pub(super) fn mcp(raw: &str) -> io::Result<Fields> {
    let data = parse_json(raw)?;
    let mut out = Fields::new();
    if let Some(servers) = data.get("mcpServers").and_then(Json::as_object) {
        for (server, entry) in servers {
            let prefix = format!("mcp/.mcp.json/{server:?}");
            for key in [
                "command",
                "args",
                "env",
                "disabled",
                "transport",
                "url",
                "headers",
                "allowInsecureWs",
                "allow_insecure_ws",
                "toolPolicy",
                "tool_policy",
            ] {
                if let Some(v) = entry.get(key) {
                    out.insert(format!("{prefix}/{key}"), digest(v.to_string()));
                }
            }
            // Bind the existence of the server even if all options use defaults.
            out.insert(format!("{prefix}/server"), digest(server));
        }
    }
    Ok(out)
}

pub(super) const HOOK_FILES: [&str; 6] = [
    ".archon/settings.json",
    ".claude/settings.json",
    ".archon/hooks.toml",
    ".claude/hooks.toml",
    ".archon/hooks.local.toml",
    ".claude/hooks.local.toml",
];

pub(super) fn hooks(files: &Fields) -> io::Result<Fields> {
    let mut out = Fields::new();
    for (file, raw) in files {
        let prefix = format!("hooks/{file}");
        if file.ends_with(".json") {
            if let Some(hooks) = parse_json(raw)?.get("hooks").and_then(Json::as_object) {
                for (event, body) in hooks {
                    out.insert(format!("{prefix}/{event:?}"), digest(body.to_string()));
                }
            }
        } else {
            let data = parse_toml(raw)?;
            if let Some(events) = data.get("hooks").and_then(toml::Value::as_table) {
                for (event, body) in events {
                    out.insert(format!("{prefix}/{event:?}"), digest(body.to_string()));
                }
            }
            select(&mut out, &prefix, &data, &["overrides"]);
        }
    }
    Ok(out)
}

pub(super) fn hook_files(root: &Path) -> io::Result<Fields> {
    let mut files = Fields::new();
    for name in HOOK_FILES {
        if let Some(raw) = text(&root.join(name))? {
            files.insert(name.to_owned(), raw);
        }
    }
    Ok(files)
}

pub(super) fn openbb(root: &Path) -> io::Result<Fields> {
    let mut out = Fields::new();
    let file = if cfg!(windows) {
        ".archon/tools/openbb-venv/Scripts/python.exe"
    } else {
        ".archon/tools/openbb-venv/bin/python"
    };
    let path = root.join(file);
    if path.try_exists()? {
        if !path.is_file() {
            return Err(io::Error::other("Invalid OpenBB interpreter"));
        }
        let mut hash = Sha256::new();
        io::copy(&mut fs::File::open(&path)?, &mut hash)?;
        out.insert(
            format!("openbb/{file}/contents"),
            format!("{:x}", hash.finalize()),
        );
        out.insert(
            format!("openbb/{file}/path"),
            digest(path.canonicalize()?.as_os_str().as_encoded_bytes()),
        );
    }
    Ok(out)
}

fn child_dirs(parent: &Path) -> io::Result<Vec<std::path::PathBuf>> {
    if !parent.try_exists()? {
        return Ok(Vec::new());
    }
    let mut dirs = Vec::new();
    for dir in fs::read_dir(parent)? {
        let path = dir?.path();
        if path.is_dir() {
            dirs.push(path);
        }
    }
    Ok(dirs)
}

fn agent_hooks(root: &Path, out: &mut Fields) -> io::Result<()> {
    let mut dirs = child_dirs(&root.join(".archon/agents/custom"))?;
    for plugin in child_dirs(&root.join(".archon/plugins"))? {
        dirs.extend(child_dirs(&plugin.join("agents"))?);
    }
    for dir in dirs {
        let path = dir.join("meta.json");
        if let Some(raw) = text(&path)?
            && let Some(hooks) = parse_json(&raw)?.get("hooks")
        {
            let label = path
                .strip_prefix(root)
                .map_err(io::Error::other)?
                .to_str()
                .ok_or_else(|| io::Error::other("Invalid agent path"))?
                .replace('\\', "/");
            out.insert(format!("agents/{label:?}/hooks"), digest(hooks.to_string()));
        }
    }
    Ok(())
}

pub(super) fn capture(root: &Path) -> io::Result<Fields> {
    let mut out = hooks(&hook_files(root)?)?;
    for file in [".archon/config.toml", ".archon/config.local.toml"] {
        if let Some(raw) = text(&root.join(file))? {
            config(&mut out, file, &parse_toml(&raw)?);
        }
    }
    if let Some(raw) = text(&root.join(".archon/policy.toml"))? {
        out.extend(docs(&raw)?);
    }
    if let Some(raw) = text(&root.join(".mcp.json"))? {
        out.extend(mcp(&raw)?);
    }
    agent_hooks(root, &mut out)?;
    out.extend(openbb(root)?);
    Ok(out)
}
