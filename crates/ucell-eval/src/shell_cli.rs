//! Bounded line/block Shell protocol; prompts only on an interactive terminal.
use super::*;
use std::io::{BufRead, IsTerminal};
use crate::shell::{Config, Session};

const HELP: &str = ":help, :bindings, :definitions, :drop NAME, :reset, :quit\n:load MODULE checks and loads a dotted module name from --module-root (default: .).\n:reload checks all explicitly loaded modules and their dependencies before replacing them together.\n:modules lists explicit imports and all loaded modules, including dependencies.\n:load and :reload never execute module initialization, main, or other module code.\n:reset clears bindings, definitions, and modules.\n:begin / :end submit a multiline block; :abort discards it.\nStatements and expressions retain root bindings, including across implicit suspension.\nOrdinary fn calls infer suspension; fn_ref callbacks retain captured values. std::time::sleep_ms is supported; each request finishes before the next begins.\nSubmit fn/async fn/struct/enum definitions separately. Use clone for consumed Owned bindings.";
fn write_line(text: &str) -> bool {
    let mut output = io::stdout().lock();
    writeln!(output, "{text}").and_then(|()| output.flush()).is_ok()
}
fn event(name: &str, detail: &str, json: bool) -> bool {
    if !json { return write_line(detail); }
    let mut writer = Json::new();
    let result = (|| {
        writer.raw("{\"event\":")?; writer.string(name)?;
        writer.raw(",\"protocol\":\"cer-shell-v1\",\"detail\":")?;
        writer.string(detail)?; writer.raw("}")
    })();
    result.is_ok() && write_line(&writer.text)
}
fn response(id: u64, result: std::result::Result<Execution, Vec<Diagnostic>>, json: bool) -> bool {
    if !json {
        return plain_response(result).is_ok();
    }
    let fallback = "{\"ok\":false,\"exitCode\":1,\"result\":null,\"stdout\":\"\",\"diagnostics\":[{\"stage\":\"output\",\"code\":\"E_JSON_LIMIT\",\"message\":\"Shell result exceeds report limit\"}],\"checkedOnly\":false,\"resultType\":null,\"stats\":null}";
    let encoded = encode_report(&result).unwrap_or_else(|()| fallback.into());
    let mut writer = Json::new();
    if writer.raw(&format!("{{\"requestId\":\"{id}\",")).and_then(|()| writer.raw(&encoded[1..])).is_err() {
        return write_line(&format!("{{\"requestId\":\"{id}\",{}", &fallback[1..]));
    }
    write_line(&writer.text)
}
// Unlike a one-shot command, semantic failure must not be confused with
// stdout failure. Use fallible writes so a broken pipe closes the Shell.
fn plain_response(result: std::result::Result<Execution, Vec<Diagnostic>>) -> io::Result<()> {
    let mut output = io::stdout().lock();
    let mut errors = io::stderr().lock();
    match result {
        Err(diagnostics) => for diagnostic in diagnostics {
            if let Some(location) = diagnostic.location {
                writeln!(errors, "{}:{}: {}: {}", location.line, location.column, diagnostic.code, diagnostic.message)?;
            } else { writeln!(errors, "{}: {}", diagnostic.code, diagnostic.message)?; }
        },
        Ok(execution) if execution.checked_only => {
            writeln!(output, "checked: {}", execution.result_type.as_ref().map(type_name).unwrap_or_else(|| "unit".into()))?;
        }
        Ok(execution) => {
            output.write_all(&execution.outcome.output)?;
            if let Some(error) = execution.outcome.error { writeln!(errors, "{}: {error}", error.code())?; }
            else if let (Some(shape), Some(value)) = (execution.result_type, execution.outcome.reply) {
                match value {
                    Value::I64(value) => writeln!(output, "{value}")?,
                    Value::U64(value) => writeln!(output, "{value}")?,
                    Value::Bool(value) => writeln!(output, "{value}")?,
                    value => {
                        let mut writer = Json::new();
                        if writer.value(&shape, &value).is_err() { writeln!(errors, "E_JSON_LIMIT: result exceeds display limit")?; }
                        else { writeln!(output, "{}", writer.text)?; }
                    }
                }
            }
        }
    }
    output.flush()?; errors.flush()
}
fn metadata(session: &Session, definitions: bool, json: bool) -> bool {
    if !json {
        let lines = if definitions { session.definitions().into_iter().map(str::to_owned).collect::<Vec<_>>() }
            else { session.bindings().into_iter().map(|(name, shape)| format!("{name}: {}", type_name(&session.display_shape(shape)))).collect() };
        return write_line(&lines.join("\n"));
    }
    let mut writer = Json::new();
    let result = (|| {
        writer.raw(if definitions { "{\"event\":\"definitions\",\"definitions\":[" } else { "{\"event\":\"bindings\",\"bindings\":[" })?;
        if definitions {
            for (index, name) in session.definitions().iter().enumerate() {
                if index != 0 { writer.raw(",")?; } writer.string(name)?;
            }
        } else {
            for (index, (name, shape)) in session.bindings().iter().enumerate() {
                if index != 0 { writer.raw(",")?; }
                writer.raw("{\"name\":")?; writer.string(name)?;
                writer.raw(",\"type\":")?; writer.string(&type_name(&session.display_shape(shape)))?; writer.raw("}")?;
            }
        }
        writer.raw("],\"checkedOnly\":")?;
        writer.raw(if session.check_only() { "true}" } else { "false}" })
    })();
    result.is_ok() && write_line(&writer.text)
}
fn module_metadata(session: &Session, json: bool) -> bool {
    let imports = session.module_imports();
    let modules = session.modules();
    if !json {
        return write_line(&format!("imports: {}\nall modules: {}",
            if imports.is_empty() { "(none)".into() } else { imports.join(", ") },
            if modules.is_empty() { "(none)".into() } else { modules.join(", ") }));
    }
    let mut writer = Json::new();
    let result = (|| {
        writer.raw("{\"event\":\"modules\",\"imports\":[")?;
        for (index, name) in imports.iter().enumerate() {
            if index != 0 { writer.raw(",")?; } writer.string(name)?;
        }
        writer.raw("],\"allmodules\":[")?;
        for (index, name) in modules.iter().enumerate() {
            if index != 0 { writer.raw(",")?; } writer.string(name)?;
        }
        writer.raw("],\"checkedOnly\":")?;
        writer.raw(if session.check_only() { "true}" } else { "false}" })
    })();
    result.is_ok() && write_line(&writer.text)
}
fn module_name(name: &str) -> bool {
    name.split('.').all(|part| {
        let mut bytes = part.bytes();
        matches!(bytes.next(), Some(byte) if byte.is_ascii_alphabetic() || byte == b'_')
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    })
}
fn read_line(input: &mut impl BufRead) -> std::result::Result<Option<String>, String> {
    let mut bytes = Vec::new();
    loop {
        let chunk = input.fill_buf().map_err(|error| error.to_string())?;
        if chunk.is_empty() { if bytes.is_empty() { return Ok(None); } break; }
        let count = chunk.iter().position(|byte| *byte == b'\n').map_or(chunk.len(), |index| index + 1);
        if bytes.len().saturating_add(count) > MAX_SOURCE_BYTES { return Err("Shell input line exceeds 64 KiB".into()); }
        let complete = chunk[count - 1] == b'\n';
        bytes.extend_from_slice(&chunk[..count]); input.consume(count);
        if complete { break; }
    }
    String::from_utf8(bytes).map(Some).map_err(|_| "Shell input must be UTF-8".into())
}
pub(super) fn run(parsed: Arguments) -> i32 {
    let config = Config { options: parsed.options, check_only: parsed.runtime.check_only,
        request_timeout: Duration::from_millis(parsed.timeout_ms.unwrap_or(30_000)),
        module_root: parsed.module_root.unwrap_or_else(|| ".".into()) };
    let mut session = match Session::new(config) { Ok(session) => session, Err(errors) => return render(Err(errors), parsed.json) };
    let stdin = io::stdin();
    let interactive = stdin.is_terminal() && !parsed.json;
    let mut input = stdin.lock();
    if (interactive || parsed.json) && !event("ready", if session.check_only() { "Shell static check session" } else { "ucell Shell; :help for commands" }, parsed.json) { return 1; }
    let mut block: Option<String> = None;
    let mut next = 1u64;
    let mut failed = false;
    loop {
        if interactive {
            let mut prompt = io::stderr().lock();
            if write!(prompt, "{}", if block.is_some() { "... " } else { ">>> " }).and_then(|()| prompt.flush()).is_err() { return 1; }
        }
        let line = match read_line(&mut input) {
            Ok(Some(line)) => line,
            Ok(None) => {
                if block.is_some() {
                    response(next, Err(vec![Diagnostic::new("protocol", "E_SHELL_BLOCK", "EOF before :end; multiline submission discarded")]), parsed.json);
                    return 1;
                }
                return if (!parsed.json || event("closed", "eof", true)) && !(session.check_only() && failed) { 0 } else { 1 };
            }
            Err(error) => { response(next, Err(vec![Diagnostic::new("input", "E_INPUT", error)]), parsed.json); return 1; }
        };
        let command = line.trim();
        let top_level = block.is_none();
        let source = if let Some(buffer) = block.as_mut() {
            if command == ":abort" {
                block = None;
                if !event("aborted", "multiline submission discarded", parsed.json) { return 1; }
                continue;
            }
            if command == ":end" { block.take().unwrap() } else {
                if buffer.len().saturating_add(line.len()) > MAX_SOURCE_BYTES {
                    response(next, Err(vec![Diagnostic::new("input", "E_SOURCE_LIMIT", "Shell multiline submission exceeds 64 KiB")]), parsed.json);
                    return 1;
                }
                buffer.push_str(&line); continue;
            }
        } else {
            if command.is_empty() { continue; }
            match command {
                ":quit" => return if (!parsed.json || event("closed", "quit", true)) && !(session.check_only() && failed) { 0 } else { 1 },
                ":help" => { if !event("help", HELP, parsed.json) { return 1; } continue; }
                ":bindings"|":definitions" => { if !metadata(&session, command == ":definitions", parsed.json) { return 1; } continue; }
                ":modules" => { if !module_metadata(&session, parsed.json) { return 1; } continue; }
                ":reset" => { session.reset(); if !event("reset", "bindings, definitions, modules, and Shared resources cleared", parsed.json) { return 1; } continue; }
                ":begin" => { block = Some(String::new()); continue; }
                _ => {},
            }
            if let Some(name) = command.strip_prefix(":drop ") {
                let removed = session.drop_binding(name.trim());
                if !event(if removed { "dropped" } else { "missing" }, name.trim(), parsed.json) { return 1; }
                continue;
            }
            line
        };
        let Some(after) = next.checked_add(1) else { return 1; };
        let id = next; next = after;
        let mut words = source.split_whitespace();
        let result = if top_level && words.clone().next() == Some(":load") {
            words.next();
            match (words.next(), words.next()) {
                (Some(name), None) if module_name(name) => session.load_module(name),
                _ => Err(vec![Diagnostic::new("protocol", "E_PROTOCOL", "usage: :load MODULE (one dotted module name, without a path or quotes)")]),
            }
        } else if top_level && words.clone().next() == Some(":reload") {
            if source.trim() == ":reload" { session.reload_modules() }
            else { Err(vec![Diagnostic::new("protocol", "E_PROTOCOL", "usage: :reload (no arguments)")]) }
        } else if source.trim_start().starts_with(':') {
            Err(vec![Diagnostic::new("protocol", "E_PROTOCOL", "unknown Shell command; use :help")])
        } else { session.submit(&source) };
        failed |= !matches!(&result, Ok(execution) if execution.outcome.error.is_none());
        if !response(id, result, parsed.json) { return 1; }
    }
}
