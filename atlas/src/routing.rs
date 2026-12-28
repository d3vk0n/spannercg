// Route only clear change requests. The prompt never becomes a task title,
// evidence, shell argument or model-visible instruction.
use crate::{context, index, query::App, team};
use serde_json::{Value, json};
use std::io::Read;

// Keep orchestration for multi-file work and explicit graph requests.
// Only bypass the prompt hook for a narrow edit with a concrete location.
fn local_edit(text: &str) -> bool {
    use std::sync::LazyLock;
    static FILE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)[\w-]+\.(?:rs|js|mjs|jsx|tsx?|py|go|java|cpp|h|css|html|md|json|toml|ya?ml)\b",
        )
        .unwrap()
    });
    text.chars().count() <= 180
        && !text.contains('\n')
        && FILE.find_iter(text).take(2).count() == 1
        && ![
            "atlas",
            "impact",
            "caller",
            "depend",
            "across",
            "multiple",
            "refactor",
            "all ",
            "public",
            "api",
            "миграц",
            "вызов",
            "вызыва",
            "завис",
            "влия",
            "рефактор",
            "публич",
            "во всех",
            "проект",
        ]
        .iter()
        .any(|term| text.contains(term))
}

pub(crate) fn classify(text: &str) -> Option<&'static str> {
    let s = text.trim().to_lowercase();
    if s.is_empty()
        || s.starts_with(['/', '>', '`', '"', '«'])
        || s.ends_with('?')
        || [
            "не меняй",
            "без правок",
            "не трогай",
            "не вноси",
            "без реализации",
            "самостоятельно без",
            "без субагентов",
            "без подагентов",
            "пока не",
            "только обсудим",
            "только в чате",
            "just discuss",
            "without subagents",
            "no subagents",
            "work alone",
            "не изменяй",
            "не правь",
            "не запускай",
            "не пиши",
            "не делай",
            "не надо",
            "без изменений",
            "без команды",
            "без агентов",
            "просто обсуд",
            "только план",
            "пока в чате",
            "только объясни",
            "do not ",
            "don't ",
            "no changes",
            "plan only",
            "just explain",
            "no agents",
            "without agents",
            "read only",
            "read-only",
        ]
        .iter()
        .any(|k| s.contains(k))
    {
        return None;
    }
    let mut words = s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .skip_while(|w| {
            matches!(
                *w,
                "давай"
                    | "пожалуйста"
                    | "теперь"
                    | "прошу"
                    | "please"
                    | "lets"
                    | "сразу"
                    | "надо"
                    | "нужно"
                    | "сначала"
            )
        });
    let first = words.next()?;
    if !matches!(
        first,
        "реализуй"
            | "реализовать"
            | "внедри"
            | "сделай"
            | "разбей"
            | "доработай"
            | "отремонтируй"
            | "напиши"
            | "создай"
            | "создать"
            | "встрой"
            | "добавь"
            | "добавить"
            | "исправь"
            | "исправить"
            | "почини"
            | "пофикси"
            | "обнови"
            | "обновить"
            | "переделай"
            | "перепиши"
            | "оптимизируй"
            | "отрефактори"
            | "разработай"
            | "рефактори"
            | "implement"
            | "build"
            | "create"
            | "add"
            | "fix"
            | "refactor"
            | "rewrite"
            | "integrate"
            | "migrate"
            | "update"
            | "optimize"
            | "patch"
            | "repair"
    ) {
        return None;
    }
    let object = words.next()?;
    if matches!(
        object,
        "план"
            | "описание"
            | "письмо"
            | "стих"
            | "сообщение"
            | "рассказ"
            | "таблицу"
            | "список"
            | "резюме"
            | "обзор"
            | "отчёт"
            | "отчет"
            | "пример"
            | "plan"
            | "summary"
            | "example"
    ) {
        return None;
    }
    if [
        "миграци",
        "авторизац",
        "аутентификац",
        "платеж",
        "платёж",
        "архитектур",
        "базу данных",
        "нескольк",
        "кроссплатформ",
        "migration",
        "migrate",
        "authentication",
        "authorization",
        "payment",
        "architecture",
        "cross-platform",
        "database",
    ]
    .iter()
    .any(|k| s.contains(k))
        || (["frontend", "фронт"].iter().any(|k| s.contains(k))
            && ["backend", "бэк", "бекенд"].iter().any(|k| s.contains(k)))
    {
        return Some("large");
    }
    if matches!(
        first,
        "fix" | "patch" | "update" | "исправь" | "обнови" | "почини"
    ) && local_edit(&s)
    {
        return None;
    }
    if ["опечат", "typo", "правописан", "цвет кнопки", "spelling"]
        .iter()
        .any(|k| s.contains(k))
    {
        return None;
    }
    if matches!(
        first,
        "исправь" | "исправить" | "почини" | "пофикси" | "fix" | "patch" | "repair"
    ) && s.chars().count() < 180
    {
        return Some("small");
    }
    Some("normal")
}

fn continuation(text: &str) -> bool {
    matches!(
        text.trim()
            .trim_end_matches(['.', '!'])
            .to_lowercase()
            .as_str(),
        "продолжай" | "продолжи" | "продолжим" | "continue" | "resume" | "keep going"
    )
}

// Process-local only. Retain bounded references, never the prompt or chat history.
#[derive(Default)]
pub(crate) struct Hints(std::collections::VecDeque<(String, String, String)>);

impl Hints {
    fn replace(&mut self, root: &str, session: &str, note: Option<&str>) {
        self.0.retain(|(r, s, _)| r != root || s != session);
        if let Some(note) = note {
            self.0
                .push_front((root.into(), session.into(), note.into()));
            self.0.truncate(64);
        }
    }

    fn recall(&self, root: &str, session: &str) -> Option<String> {
        let (_, _, note) = self.0.iter().find(|(r, s, _)| r == root && s == session)?;
        Some(format!(
            "Earlier Codex request in this session. References may be stale. Use atlas_resume only for a known matching workflow. {note}"
        ))
    }

    pub(crate) fn route(&mut self, app: &mut App, p: &Value) -> Option<String> {
        if !crate::control::enabled() {
            return None;
        }
        if p["client"] != "codex" {
            return team_route(app, p);
        }
        let root = context::project(p["cwd"].as_str()?)?;
        if !app.graphs.contains_key(&root) {
            return None;
        }
        let session = p["session"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256)?;
        let text = p["prompt"].as_str().filter(|s| s.len() <= 32768)?;
        if continuation(text) {
            return self.recall(&root, session);
        }
        classify(text)?;
        let card = team_route(app, p);
        let note = context::lookup(app, &json!({"cwd":root,"q":text}));
        self.replace(&root, session, note.as_deref());
        match (card, note) {
            (Some(card), Some(note)) => Some(format!("{card}\n{note}")),
            (card, note) => card.or(note),
        }
    }
}

fn team_route(app: &mut App, p: &Value) -> Option<String> {
    let root = context::project(p["cwd"].as_str()?)?;
    if !app.graphs.contains_key(&root) || !team::enabled() {
        return None;
    }
    let client = match p["client"].as_str()? {
        "codex" => "Codex",
        "claude" => "Claude",
        "dsh" => "Harness",
        _ => return None,
    };
    let text = p["prompt"].as_str()?;
    let size = classify(text)?;
    let session = p["session"].as_str().filter(|s| !s.is_empty())?;
    let turn = p["turn"].as_str().unwrap_or("");
    let key = index::hash(&json!([client, session, turn, text]).to_string());
    let card = team::automatic(app, &root, client, size, &key)?;
    let id = card["task"].as_str()?;
    let role = card["role"].as_str()?;
    let revision = card["revision"].as_u64()?;
    if card["state"] != "ready" {
        return Some(format!(
            "Atlas routed this request to existing team_task {id}. Inspect its status and do not duplicate or restart ongoing work."
        ));
    }
    let kind = if size == "small" {
        "Handle the fix and tests sequentially without an extra worker."
    } else if client == "Harness" {
        "When delegation is permitted, start analyst, architect and reviewer with owner Atlas for a native advisory worker. Check its report before passing."
    } else {
        "For nontrivial work use the client's native subagent capability for an independent architecture or review stage when allowed. If unavailable perform the stages yourself and identify them as sequential."
    };
    Some(format!(
        "Atlas routed an implementation request to team_task {id} ({size}, {role}, revision {revision}). Reuse this card, do not create a duplicate. For shared cross-model workflow state, call atlas_orchestrate with card set to {id} and the explicit requirement. Confirm the request is actionable. Start the ready role with your actual owner, a short sanitized title and acceptance criteria. {kind} Record evidence after each stage. Respect user limits. No authorization to act beyond the request."
    ))
}

// Hook output is optional. A missing server must never block the user's message.
pub(crate) fn run(client: &str) -> Option<Value> {
    if !crate::control::enabled() {
        return None;
    }
    let input: Value = serde_json::from_reader(std::io::stdin().take(2_000_000)).ok()?;
    let label = match client {
        "codex" => "Codex",
        "claude" => "Claude",
        _ => return None,
    };
    if let Some(event @ ("SubagentStart" | "SubagentStop")) = input["hook_event_name"].as_str() {
        let id = input["agent_id"].as_str()?;
        let actor = format!("{label} / {}", &index::hash(id)[..8]);
        let kind = input["agent_type"]
            .as_str()
            .filter(|v| {
                v.len() <= 60 && v.chars().all(|c| c.is_alphanumeric() || "-_:.".contains(c))
            })
            .unwrap_or("agent");
        let state = if event == "SubagentStart" {
            "running"
        } else {
            "completed"
        };
        let msg = json!({"method":"atlas/team","params":{"cwd":input["cwd"],"actor":actor,"state":state,"action":kind}});
        let _ = crate::mcp::exchange("atlas.sock", &msg.to_string(), 2);
        return Some(json!({}));
    }
    if input["permission_mode"] == "plan"
        || input["hook_event_name"] != "UserPromptSubmit"
        || input.get("agent_id").is_some_and(|id| !id.is_null())
    {
        return None;
    }
    let text = input["prompt"].as_str()?;
    if text.len() > 32_768
        || (classify(text).is_none() && !(client == "codex" && continuation(text)))
    {
        return None;
    }
    let params = json!({"cwd":input["cwd"],"client":client,"prompt":text,"session":input["session_id"],"turn":input["turn_id"]});
    let message = json!({"method":"atlas/route","params":params}).to_string();
    let result = crate::mcp::exchange("atlas.sock", &message, 2).ok()?;
    if result.is_empty() {
        return None;
    }
    Some(
        json!({"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":result}}),
    )
}

#[test]
fn intent_is_conservative() {
    for s in [
        "Привет",
        "Fix the label in src/view.tsx",
        "Обнови заголовок в README.md",
        "Сделай план релиза",
        "Напиши стих",
        "Добавь обработчик без правок",
        "Как исправить баг?",
        "Объясни как добавить API",
        "исправь опечатку",
        "Давай обсудим архитектуру",
        "Не меняй код",
        "Implement a feature?",
        "Fix this, no changes yet",
        "/help",
        "add test without agents",
    ] {
        assert_eq!(classify(s), None, "{s}");
    }
    for (s, size) in [
        ("Почини обработчик", "small"),
        ("Fix callers of src/view.tsx", "small"),
        ("Fix a.rs and b.rs", "small"),
        ("Fix authentication in auth.rs", "large"),
        ("Исправь зависимости в src/main.rs", "small"),
        ("Давай реализуй 0.8.1", "normal"),
        ("Please implement payment validation", "large"),
        ("Добавь авторизацию", "large"),
        ("Refactor parser", "normal"),
    ] {
        assert_eq!(classify(s), Some(size), "{s}");
    }
}

#[test]
fn codex_recall_is_bounded_and_session_scoped() {
    assert!(continuation(" Продолжай! "));
    assert!(!continuation("Continue fixing the parser"));
    let mut hints = Hints::default();
    hints.replace("/a", "1", Some("old"));
    assert!(hints.recall("/b", "1").is_none());
    assert!(hints.recall("/a", "2").is_none());
    hints.replace("/a", "1", Some("new"));
    assert!(hints.recall("/a", "1").unwrap().ends_with("new"));
    hints.replace("/a", "1", None);
    assert!(hints.recall("/a", "1").is_none());
    for i in 0..65 {
        hints.replace("/a", &i.to_string(), Some("note"));
    }
    assert!(hints.recall("/a", "0").is_none());
    assert_eq!(hints.0.len(), 64);
}
