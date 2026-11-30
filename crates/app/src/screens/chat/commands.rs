//! Composer commands. The chat has no mode switches on screen: who answers is picked with
//! the target chip (a menu) or typed:
//!
//! - `/run <pipeline> <task>` starts a pipeline (the engine reads it from the message),
//! - `@agent <message>` hands the chat to a saved agent (also read by the engine),
//! - `/plan [task]` switches to the orchestrator (and sends the task, if any),
//! - `/model <model>` talks to a model directly,
//! - `/folder [path]` sets (or clears) the folder agents work in.
//!
//! `/plan`, `/model` and `/folder` run in the app before anything is sent.

use harness_core::{ChatMode, Id};

use super::data::{short_model, Pickers};
use super::Settings;

/// What choosing a suggestion does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Pick {
    /// Replace the composer text and keep typing.
    Insert(String),
    /// Talk to this model directly (the orchestrator keeps planning, with this model).
    Model(String),
    Agent(Id),
    Orchestrator,
    /// Open the system folder picker.
    ChooseFolder,
    Folder(Option<String>),
}

/// One entry of the popup over the message box.
#[derive(Clone, Debug)]
pub(super) struct Suggestion {
    /// Heading the entry is listed under.
    pub section: &'static str,
    pub label: String,
    pub detail: String,
    pub pick: Pick,
    /// What the chat uses now (gets a check mark).
    pub current: bool,
}

impl Suggestion {
    fn new(
        section: &'static str,
        label: impl Into<String>,
        detail: impl Into<String>,
        pick: Pick,
    ) -> Self {
        Suggestion {
            section,
            label: label.into(),
            detail: detail.into(),
            pick,
            current: false,
        }
    }
    fn current(mut self, yes: bool) -> Self {
        self.current = yes;
        self
    }
}

/// The commands `/` lists.
pub(super) const COMMANDS: [(&str, &str); 5] = [
    ("/run", "start a pipeline: /run <pipeline> <task>"),
    (
        "/plan",
        "the orchestrator plans, you approve, sub-agents do it",
    ),
    ("/model", "talk to a model directly"),
    ("/folder", "the folder agents read and change"),
    ("@agent", "hand it to a saved agent"),
];

/// A command the app runs itself instead of sending the text.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Local {
    /// Empty: keep the model, leave agent / pipeline mode.
    Model(String),
    /// Switch to the orchestrator; a non-empty task is sent right away.
    Plan(String),
    /// None clears the folder.
    Folder(Option<String>),
}

/// `/name` alone or followed by whitespace: the rest, trimmed. `/planner` is not `/plan`.
fn command<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(name)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

pub(super) fn parse_local(text: &str) -> Option<Local> {
    let text = text.trim_start();
    if let Some(rest) = command(text, "/model") {
        return Some(Local::Model(rest.to_string()));
    }
    if let Some(rest) = command(text, "/plan") {
        return Some(Local::Plan(rest.to_string()));
    }
    if let Some(rest) = command(text, "/folder") {
        return Some(Local::Folder((!rest.is_empty()).then(|| rest.to_string())));
    }
    None
}

/// The model `/model <name>` means: a known model by id or short name, else the text as given.
pub(super) fn resolve_model(models: &[String], name: &str) -> String {
    let n = name.trim();
    models
        .iter()
        .find(|m| m.eq_ignore_ascii_case(n) || short_model(m).eq_ignore_ascii_case(n))
        .or_else(|| {
            // A unique tail match: `claude-opus-5-5` for `nr/cc/claude-opus-5-5`.
            let mut tails = models.iter().filter(|m| {
                m.to_lowercase()
                    .ends_with(&format!("/{}", n.to_lowercase()))
            });
            match (tails.next(), tails.next()) {
                (Some(m), None) => Some(m),
                _ => None,
            }
        })
        .cloned()
        .unwrap_or_else(|| n.to_string())
}

/// Settings after `/model` (or picking a model in the menu).
pub(super) fn with_model(mut s: Settings, model: &str) -> Settings {
    if !model.is_empty() {
        s.model = model.to_string();
    }
    if matches!(s.mode, ChatMode::Agent | ChatMode::Pipeline) {
        s.mode = ChatMode::Direct;
    }
    s
}

fn matches_model(m: &str, q: &str) -> bool {
    q.is_empty() || m.to_lowercase().contains(q) || short_model(m).to_lowercase().contains(q)
}

/// Suggestions for what is being typed: `/…` commands, `/run` pipelines, `/model` models,
/// `/folder` actions, `@` agents.
pub(super) fn typed(text: &str, p: &Pickers, s: &Settings) -> Vec<Suggestion> {
    let mut out = vec![];
    if let Some(rest) = text.strip_prefix("/run ") {
        if rest.contains(char::is_whitespace) {
            return out;
        }
        let q = harness_engine::git::slug(rest);
        for pl in &p.pipelines {
            let slug = harness_engine::git::slug(&pl.name);
            if slug.starts_with(&q) || pl.name.to_lowercase().starts_with(&rest.to_lowercase()) {
                out.push(Suggestion::new(
                    "Pipelines",
                    slug.clone(),
                    pl.name.clone(),
                    Pick::Insert(format!("/run {slug} ")),
                ));
            }
        }
    } else if let Some(rest) = text.strip_prefix("/model ") {
        let q = rest.trim().to_lowercase();
        let direct = !matches!(s.mode, ChatMode::Agent | ChatMode::Pipeline);
        for m in p.models.iter().filter(|m| matches_model(m, &q)) {
            out.push(
                Suggestion::new("Models", short_model(m), m.clone(), Pick::Model(m.clone()))
                    .current(direct && *m == s.model),
            );
        }
        out.truncate(8);
        return out;
    } else if let Some(rest) = text.strip_prefix("/folder ") {
        if rest.trim().is_empty() {
            out.push(Suggestion::new(
                "Folder",
                "Choose a folder…",
                "or type a path and press Enter",
                Pick::ChooseFolder,
            ));
            if let Some(cwd) = s.cwd.as_deref().filter(|c| !c.is_empty()) {
                out.push(Suggestion::new(
                    "Folder",
                    "No folder",
                    format!("stop using {cwd}"),
                    Pick::Folder(None),
                ));
            }
        }
    } else if text.starts_with('/') && !text.contains(char::is_whitespace) {
        for (cmd, what) in COMMANDS {
            let shown = if cmd.starts_with('@') {
                text == "/"
            } else {
                cmd.starts_with(text)
            };
            if shown {
                let insert = if cmd.starts_with('@') {
                    "@".to_string()
                } else {
                    format!("{cmd} ")
                };
                out.push(Suggestion::new("Commands", cmd, what, Pick::Insert(insert)));
            }
        }
    } else if let Some(rest) = text.strip_prefix('@') {
        if rest.contains(char::is_whitespace) {
            return out;
        }
        let q = rest.to_lowercase();
        // The engine reads one word after `@`: names with spaces can't be addressed.
        for a in p
            .agents
            .iter()
            .filter(|a| !a.name.contains(char::is_whitespace))
        {
            if a.name.to_lowercase().starts_with(&q) {
                out.push(Suggestion::new(
                    "Agents",
                    format!("@{}", a.name),
                    if a.description.is_empty() {
                        short_model(&a.model)
                    } else {
                        a.description.clone()
                    },
                    Pick::Insert(format!("@{} ", a.name)),
                ));
            }
        }
    }
    out.truncate(6);
    out
}

/// The target chip's menu: every model, the orchestrator, every agent, and how to run a
/// pipeline.
pub(super) fn target_menu(p: &Pickers, s: &Settings) -> Vec<Suggestion> {
    let mut out = vec![];
    let mut models = p.models.clone();
    if !s.model.is_empty() && !models.contains(&s.model) {
        models.insert(0, s.model.clone());
    }
    for m in &models {
        out.push(
            Suggestion::new("Model", short_model(m), m.clone(), Pick::Model(m.clone()))
                .current(s.mode == ChatMode::Direct && *m == s.model),
        );
    }
    let model = short_model(&s.model);
    out.push(
        Suggestion::new(
            "Plan & delegate",
            "Orchestrator",
            if model.is_empty() {
                "plans it, you approve, sub-agents do the parts".to_string()
            } else {
                format!("{model} plans it, you approve, sub-agents do the parts")
            },
            Pick::Orchestrator,
        )
        .current(s.mode == ChatMode::Orchestrator),
    );
    for a in &p.agents {
        out.push(
            Suggestion::new(
                "Agents",
                a.name.clone(),
                if a.description.is_empty() {
                    short_model(&a.model)
                } else {
                    a.description.clone()
                },
                Pick::Agent(a.id.clone()),
            )
            .current(s.mode == ChatMode::Agent && s.agent_id.as_ref() == Some(&a.id)),
        );
    }
    if !p.pipelines.is_empty() {
        out.push(Suggestion::new(
            "Pipelines",
            "/run",
            "start one: /run <pipeline> <task>",
            Pick::Insert("/run ".into()),
        ));
    }
    out
}

/// Last part of a folder path, for the chip: `~/code/app` → `app`.
pub(super) fn folder_name(path: &str) -> String {
    let t = path.trim_end_matches(['/', '\\']);
    match t.rsplit(['/', '\\']).next() {
        Some(n) if !n.is_empty() => n.to_string(),
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pickers(models: &[&str]) -> Pickers {
        Pickers {
            models: models.iter().map(|m| m.to_string()).collect(),
            agents: vec![],
            pipelines: vec![],
        }
    }

    #[test]
    fn parses_local_commands() {
        assert_eq!(
            parse_local("/model opus"),
            Some(Local::Model("opus".into()))
        );
        assert_eq!(parse_local("/model"), Some(Local::Model(String::new())));
        assert_eq!(
            parse_local("/plan fix the build"),
            Some(Local::Plan("fix the build".into()))
        );
        assert_eq!(parse_local("/plan"), Some(Local::Plan(String::new())));
        assert_eq!(
            parse_local("/folder ~/code/app "),
            Some(Local::Folder(Some("~/code/app".into())))
        );
        assert_eq!(parse_local("/folder"), Some(Local::Folder(None)));
        assert_eq!(parse_local("/planner x"), None);
        assert_eq!(parse_local("/run build x"), None);
        assert_eq!(parse_local("hello /plan"), None);
    }

    #[test]
    fn resolves_models() {
        let models = vec![
            "nr/cc/claude-opus-5-5".to_string(),
            "nr/ag/gemini-3.8-flash".to_string(),
        ];
        assert_eq!(
            resolve_model(&models, "nr/cc/claude-opus-5-5"),
            "nr/cc/claude-opus-5-5"
        );
        assert_eq!(
            resolve_model(&models, "claude-opus-5-5"),
            "nr/cc/claude-opus-5-5"
        );
        assert_eq!(resolve_model(&models, "something/else"), "something/else");
    }

    #[test]
    fn model_leaves_agent_mode_but_keeps_orchestrator() {
        let agent = Settings {
            mode: ChatMode::Agent,
            model: "a".into(),
            ..Default::default()
        };
        let s = with_model(agent, "b");
        assert_eq!((s.mode, s.model.as_str()), (ChatMode::Direct, "b"));
        let orch = Settings {
            mode: ChatMode::Orchestrator,
            model: "a".into(),
            ..Default::default()
        };
        let s = with_model(orch, "");
        assert_eq!((s.mode, s.model.as_str()), (ChatMode::Orchestrator, "a"));
    }

    #[test]
    fn slash_lists_commands() {
        let p = pickers(&[]);
        let s = Settings::default();
        let all: Vec<String> = typed("/", &p, &s).into_iter().map(|x| x.label).collect();
        assert_eq!(all, ["/run", "/plan", "/model", "/folder", "@agent"]);
        let pl: Vec<String> = typed("/pl", &p, &s).into_iter().map(|x| x.label).collect();
        assert_eq!(pl, ["/plan"]);
        assert!(typed("/plan ", &p, &s).is_empty());
    }

    #[test]
    fn model_suggestions_filter_and_mark_current() {
        let p = pickers(&["nr/cc/claude-opus-5-5", "nr/ag/gemini-3.8-flash"]);
        let s = Settings {
            model: "nr/cc/claude-opus-5-5".into(),
            ..Default::default()
        };
        let got = typed("/model gem", &p, &s);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].pick, Pick::Model("nr/ag/gemini-3.8-flash".into()));
        let all = typed("/model ", &p, &s);
        assert!(all[0].current && !all[1].current);
    }

    #[test]
    fn folder_suggestions() {
        let p = pickers(&[]);
        let mut s = Settings::default();
        assert_eq!(typed("/folder ", &p, &s).len(), 1);
        s.cwd = Some("/tmp/x".into());
        let got = typed("/folder ", &p, &s);
        assert_eq!(got[1].pick, Pick::Folder(None));
        assert!(typed("/folder /tm", &p, &s).is_empty());
    }

    #[test]
    fn menu_marks_the_current_target() {
        let p = pickers(&["m1", "m2"]);
        let s = Settings {
            mode: ChatMode::Orchestrator,
            model: "m2".into(),
            ..Default::default()
        };
        let menu = target_menu(&p, &s);
        let current: Vec<&str> = menu
            .iter()
            .filter(|x| x.current)
            .map(|x| x.label.as_str())
            .collect();
        assert_eq!(current, ["Orchestrator"]);
    }

    #[test]
    fn names_folders() {
        assert_eq!(folder_name("~/code/app"), "app");
        assert_eq!(folder_name("/home/me/proj/"), "proj");
        assert_eq!(folder_name("/"), "/");
    }
}
