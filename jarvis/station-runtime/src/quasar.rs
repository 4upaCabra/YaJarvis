use serde_json::Value;

pub fn is_voice_daemon(executable: &[u8]) -> bool {
    executable.rsplit(|&byte| byte == b'/').next() == Some(b"maind")
}

pub fn is_voice_role(arg: &[u8]) -> bool {
    // Station Midi factory-6 names the voice daemon "--cucumber".
    matches!(arg, b"--platformd" | b"--cucumber")
}

pub fn is_voice_task(task: &serde_json::Map<String, Value>) -> bool {
    task.get("path")
        .and_then(Value::as_str)
        .is_some_and(|path| is_voice_daemon(path.as_bytes()))
        && task.get("arg").and_then(Value::as_array).is_some_and(|args| {
            args.iter()
                .filter_map(Value::as_str)
                .any(|arg| is_voice_role(arg.as_bytes()))
        })
}

pub fn has_voice_task(profile: &Value) -> bool {
    match profile {
        Value::Object(object) => is_voice_task(object) || object.values().any(has_voice_task),
        Value::Array(array) => array.iter().any(has_voice_task),
        _ => false,
    }
}
