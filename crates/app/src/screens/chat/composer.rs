//! The composer: one message box. Its bar holds "Add image", the target chip (who answers:
//! a model, the orchestrator or an agent; opens a menu) and the folder chip, then Send /
//! Stop. Everything else is typed: `/` lists the commands (see `commands.rs`), `@` the
//! agents. Enter sends, Shift+Enter adds a line, Esc closes the popup.

use std::path::PathBuf;

use gpui::{
    img, Animation, AnimationExt as _, ClipboardEntry, Div, ExternalPaths, Focusable as _, Hsla,
    ObjectFit, PathPromptOptions, StyledImage as _,
};
use gpui_component::input::{IndentInline, MoveDown, MoveUp, Paste, Position};
use gpui_component::tooltip::Tooltip;
use harness_core::{Attachment, Chat, ChatMode, Status};

use super::commands::{self, Local, Pick, Suggestion};
use super::{eid, ChatScreen};
use crate::screens::prelude::*;
use crate::ui::{ButtonVariant, IconButton};

gpui::actions!(
    chat_composer,
    [
        Submit,
        SuggestUp,
        SuggestDown,
        SuggestAccept,
        Dismiss,
        PasteImage
    ]
);

/// Images per message.
pub(super) const MAX_ATTACHMENTS: usize = 5;

/// How many more images fit next to `n` attached ones.
pub(super) fn remaining_slots(n: usize) -> usize {
    MAX_ATTACHMENTS.saturating_sub(n)
}

/// "1 image", "2 images".
pub(super) fn count_noun(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// Token counts the way the design shows them: `850`, `1.4k`, `12k`.
pub(super) fn tokens_short(t: u64) -> String {
    if t < 1000 {
        return t.to_string();
    }
    let tenths = (t + 50) / 100;
    if tenths >= 100 || tenths.is_multiple_of(10) {
        format!("{}k", tenths / 10)
    } else {
        format!("{}.{}k", tenths / 10, tenths % 10)
    }
}

/// Under a thumbnail: `≈ 1.4k`, or `pasted · ≈ 0.8k`.
pub(super) fn attachment_meta(a: &Attachment) -> String {
    let t = format!("≈ {}", tokens_short(a.tokens()));
    if a.pasted {
        format!("pasted · {t}")
    } else {
        t
    }
}

/// In the composer bar: `2 images · ≈ 2.2k tokens`.
fn images_summary(n: usize, tokens: u64) -> String {
    format!(
        "{} · ≈ {} tokens",
        count_noun(n, "image"),
        tokens_short(tokens)
    )
}

/// Under the message box: what the images add to each reply.
fn images_cost_label(model: &str, tokens: u64, cost: f64) -> String {
    if cost > 0.0 {
        let price = if cost < 0.01 {
            "under $0.01".to_string()
        } else {
            format!("≈ {}", fmt_usd(cost))
        };
        if model.is_empty() {
            format!("images {price} per reply")
        } else {
            format!("{model} · images {price} per reply")
        }
    } else {
        format!("≈ {} tokens of images per reply", tokens_short(tokens))
    }
}

/// Position of suggestion `ix` among the popup's children (section headings come first).
fn child_index(sugs: &[Suggestion], ix: usize) -> usize {
    let mut headings = 0;
    let mut last = None;
    for s in sugs.iter().take(ix + 1) {
        if last != Some(s.section) {
            headings += 1;
            last = Some(s.section);
        }
    }
    ix + headings
}

impl ChatScreen {
    /// The popup's entries: the target menu while it is open, else what the text asks for.
    pub(super) fn suggestions(&self, text: &str) -> Vec<Suggestion> {
        if self.menu_open {
            commands::target_menu(&self.pickers, &self.settings())
        } else if self.suggest_dismissed {
            vec![]
        } else {
            commands::typed(text, &self.pickers, &self.settings())
        }
    }

    fn current_suggestions(&self, cx: &App) -> Vec<Suggestion> {
        let text = self.composer.read(cx).value();
        self.suggestions(&text)
    }

    fn accept_suggestion(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.current_suggestions(cx).into_iter().nth(ix) else {
            return;
        };
        self.apply_pick(s.pick, window, cx);
    }

    /// Does what a chosen entry says. A typed command is used up; a draft under the open
    /// menu stays.
    fn apply_pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        self.suggest_ix = 0;
        match pick {
            Pick::Insert(text) => {
                self.set_composer(text, window, cx);
            }
            Pick::Model(m) => {
                self.change_settings(|s| *s = commands::with_model(s.clone(), &m), cx);
                self.clear_command(window, cx);
            }
            Pick::Agent(id) => {
                self.change_settings(
                    |s| {
                        s.mode = ChatMode::Agent;
                        s.agent_id = Some(id);
                    },
                    cx,
                );
                self.clear_command(window, cx);
            }
            Pick::Orchestrator => {
                self.change_settings(|s| s.mode = ChatMode::Orchestrator, cx);
                self.clear_command(window, cx);
            }
            Pick::ChooseFolder => {
                self.clear_command(window, cx);
                self.choose_folder(cx);
            }
            Pick::Folder(f) => {
                self.change_settings(|s| s.cwd = f, cx);
                self.clear_command(window, cx);
            }
        }
        self.composer.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn set_composer(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let chars = text.chars().count() as u32;
        self.composer.update(cx, |i, cx| {
            i.set_value(text, window, cx);
            i.set_cursor_position(Position::new(0, chars), window, cx);
        });
    }

    /// Empties the message box when it holds a command (`/…`, `@…`), not a draft.
    fn clear_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim_start().to_string();
        if text.starts_with('/') {
            self.set_composer(String::new(), window, cx);
        }
    }

    fn toggle_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = !self.menu_open;
        // Start on what the chat uses now.
        self.suggest_ix = if self.menu_open {
            self.current_suggestions(cx)
                .iter()
                .position(|s| s.current)
                .unwrap_or(0)
        } else {
            0
        };
        self.scroll_menu(cx);
        self.composer.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn scroll_menu(&self, cx: &App) {
        let sugs = self.current_suggestions(cx);
        if !sugs.is_empty() {
            self.menu_scroll
                .scroll_to_item(child_index(&sugs, self.suggest_ix.min(sugs.len() - 1)));
        }
    }

    /// The system folder picker; the chosen folder becomes the chat's.
    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use folder".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                if let Some(p) = paths.into_iter().next() {
                    let cwd = p.to_string_lossy().to_string();
                    let _ = this.update(cx, |this, cx| {
                        this.change_settings(|s| s.cwd = Some(cwd), cx)
                    });
                }
            }
        })
        .detach();
    }

    fn on_submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_suggestions(cx).is_empty() {
            self.send(window, cx);
        } else {
            self.accept_suggestion(self.suggest_ix, window, cx);
        }
    }

    fn on_suggest_up(&mut self, _: &SuggestUp, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.current_suggestions(cx).len();
        if n == 0 {
            window.dispatch_action(Box::new(MoveUp), cx);
        } else {
            self.suggest_ix = (self.suggest_ix.min(n - 1) + n - 1) % n;
            self.scroll_menu(cx);
            cx.notify();
        }
    }

    fn on_suggest_down(&mut self, _: &SuggestDown, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.current_suggestions(cx).len();
        if n == 0 {
            window.dispatch_action(Box::new(MoveDown), cx);
        } else {
            self.suggest_ix = (self.suggest_ix.min(n - 1) + 1) % n;
            self.scroll_menu(cx);
            cx.notify();
        }
    }

    fn on_suggest_accept(
        &mut self,
        _: &SuggestAccept,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_suggestions(cx).is_empty() {
            window.dispatch_action(Box::new(IndentInline), cx);
        } else {
            self.accept_suggestion(self.suggest_ix, window, cx);
        }
    }

    /// Esc closes the menu or the suggestions; with neither open it goes on to the input.
    fn on_dismiss(&mut self, _: &Dismiss, _: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            self.menu_open = false;
        } else if !self.current_suggestions(cx).is_empty() {
            self.suggest_dismissed = true;
        } else {
            cx.propagate();
            return;
        }
        self.suggest_ix = 0;
        cx.notify();
    }

    // ---- images ----------------------------------------------------------------

    /// How many more images the next message can take (counting ones still being added).
    fn free_slots(&self) -> usize {
        remaining_slots(self.attachments.len() + self.adding)
    }

    fn warn_full(cx: &mut App) {
        state::toast(
            ToastKind::Warning,
            format!("Up to {MAX_ATTACHMENTS} images per message"),
            cx,
        );
    }

    /// Runs `job` on a background thread and attaches the image it saves.
    fn spawn_add(
        &mut self,
        job: impl FnOnce(&harness_engine::Engine) -> anyhow::Result<Attachment> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.adding += 1;
        cx.notify();
        let engine = state::engine(cx);
        let task = cx.background_spawn(async move { job(&engine) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                this.adding -= 1;
                match res {
                    Ok(a) => this.push_attachment(a, cx),
                    Err(e) => state::toast(ToastKind::Danger, format!("{e:#}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn push_attachment(&mut self, a: Attachment, cx: &mut Context<Self>) {
        if self.attachments.len() >= MAX_ATTACHMENTS {
            Self::discard(a.path, cx);
            Self::warn_full(cx);
        } else {
            self.attachments.push(a);
        }
    }

    /// Deletes a never-sent image file in the background.
    fn discard(path: String, cx: &mut App) {
        state::run_engine(cx, move |e| {
            e.discard_attachment(&path);
            Ok(())
        })
        .detach();
    }

    fn remove_attachment(&mut self, path: &str, cx: &mut Context<Self>) {
        let before = self.attachments.len();
        self.attachments.retain(|a| a.path != path);
        if self.attachments.len() != before {
            Self::discard(path.to_string(), cx);
        }
        cx.notify();
    }

    /// Adds image files (picked or dropped), as many as fit.
    pub(super) fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let free = self.free_slots();
        if free == 0 {
            Self::warn_full(cx);
            return;
        }
        if paths.len() > free {
            state::toast(
                ToastKind::Info,
                format!(
                    "Only {} more fit: the rest were skipped",
                    count_noun(free, "image")
                ),
                cx,
            );
        }
        for path in paths.into_iter().take(free) {
            self.spawn_add(move |e| e.add_attachment_file(&path), cx);
        }
    }

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        if self.free_slots() == 0 {
            Self::warn_full(cx);
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add image".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update(cx, |this, cx| this.add_files(paths, cx));
            }
        })
        .detach();
    }

    /// Ctrl/Cmd-V in the message box: an image on the clipboard becomes an attachment,
    /// anything else pastes as text.
    fn on_paste_image(&mut self, _: &PasteImage, window: &mut Window, cx: &mut Context<Self>) {
        let image = cx.read_from_clipboard().and_then(|item| {
            if item.text().is_some_and(|t| !t.is_empty()) {
                return None;
            }
            item.into_entries().find_map(|e| match e {
                ClipboardEntry::Image(i) => Some(i),
                _ => None,
            })
        });
        match image {
            Some(image) => {
                if self.free_slots() == 0 {
                    Self::warn_full(cx);
                    return;
                }
                let bytes = image.bytes;
                self.spawn_add(move |e| e.save_attachment_bytes(&bytes, None, true), cx);
            }
            None => window.dispatch_action(Box::new(Paste), cx),
        }
    }

    /// Sends the message box. `/model`, `/plan` and `/folder` change the chat's settings
    /// here (`/plan <task>` then sends the task); anything else goes to the engine, which
    /// reads `/run` and `@agent` itself.
    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        match commands::parse_local(&text) {
            Some(Local::Model(m)) => {
                let m = commands::resolve_model(&self.pickers.models, &m);
                self.change_settings(|s| *s = commands::with_model(s.clone(), &m), cx);
                self.set_composer(String::new(), window, cx);
            }
            Some(Local::Folder(f)) => {
                self.change_settings(|s| s.cwd = f, cx);
                self.set_composer(String::new(), window, cx);
            }
            Some(Local::Plan(task)) if task.is_empty() && self.attachments.is_empty() => {
                self.change_settings(|s| s.mode = ChatMode::Orchestrator, cx);
                self.set_composer(String::new(), window, cx);
            }
            Some(Local::Plan(task)) => {
                if self.adding > 0 {
                    state::toast(ToastKind::Info, "Still adding an image, one moment", cx);
                    return;
                }
                // Saved together with the message, so the engine sees the new mode.
                let put = self.set_local(|s| s.mode = ChatMode::Orchestrator);
                self.check_cwd(cx);
                self.send_text(task, put, window, cx);
            }
            None => self.send_text(text, None, window, cx),
        }
    }

    /// Sends text and images. With no chat open, creates one with the draft settings
    /// first; `put` is saved right before the message. While the chat's task runs, the
    /// engine turns the message into steering.
    fn send_text(
        &mut self,
        text: String,
        put: Option<Chat>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() && self.attachments.is_empty() {
            return;
        }
        if self.adding > 0 {
            state::toast(ToastKind::Info, "Still adding an image, one moment", cx);
            return;
        }
        let attachments = std::mem::take(&mut self.attachments);
        self.composer
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.feedback = false;
        self.force_bottom = true;
        self.scroll.scroll_to_bottom();
        cx.notify();

        let chat_id = self.detail.as_ref().map(|d| d.chat.id.clone());
        let draft = self.draft.clone();
        cx.spawn(async move |this, cx| {
            let id = match chat_id {
                Some(id) => id,
                None => {
                    let created = cx.update(|cx| {
                        state::run_engine(cx, move |e| {
                            let mut c = e.new_chat(draft.mode)?;
                            draft.apply(&mut c);
                            if c.model.is_empty() {
                                c.model = e.config().default_model;
                            }
                            e.store().put_chat(&c)?;
                            Ok(c.id)
                        })
                    });
                    let Ok(task) = created else { return };
                    match task.await {
                        Some(id) => {
                            let _ = this.update(cx, |this, cx| {
                                state::replace_route(
                                    Route::Chat {
                                        chat: Some(id.clone()),
                                    },
                                    cx,
                                );
                                this.select(Some(id.clone()), cx);
                            });
                            id
                        }
                        None => {
                            let _ = this.update(cx, |this, cx| {
                                this.restore_draft(text, attachments, cx);
                            });
                            return;
                        }
                    }
                }
            };
            let body = text.clone();
            let sent = attachments.clone();
            let Ok(task) = cx.update(|cx| {
                state::run_engine(cx, move |e| {
                    if let Some(c) = put {
                        e.store().put_chat(&c)?;
                    }
                    e.send_with(&id, &body, sent)
                })
            }) else {
                return;
            };
            if task.await.is_none() {
                let _ = this.update(cx, |this, cx| {
                    this.restore_draft(text, attachments, cx);
                });
            }
        })
        .detach();
    }

    /// A send failed: put the text and images back.
    fn restore_draft(
        &mut self,
        text: String,
        attachments: Vec<Attachment>,
        cx: &mut Context<Self>,
    ) {
        self.restore = Some(text);
        let room = remaining_slots(self.attachments.len());
        self.attachments
            .splice(0..0, attachments.into_iter().take(room));
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self
            .detail
            .as_ref()
            .and_then(|d| d.task.as_ref())
            .map(|t| t.id.clone())
        else {
            return;
        };
        state::run_engine(cx, move |e| e.cancel_task(&task)).detach();
    }

    /// Placeholder for the composer: who answers, and where the commands are.
    pub(super) fn placeholder_text(&self) -> SharedString {
        let s = self.settings();
        let text = match s.mode {
            ChatMode::Direct => {
                let m = super::data::short_model(&s.model);
                if m.is_empty() {
                    "Message the model · / for commands".to_string()
                } else {
                    format!("Message {m} · / for commands")
                }
            }
            ChatMode::Agent => match self.agent_name(s.agent_id.as_ref()) {
                Some(a) => format!("Ask {a} · / for commands"),
                None => "Pick an agent with @name…".into(),
            },
            ChatMode::Orchestrator => "Describe the task; it is planned first…".into(),
            ChatMode::Pipeline => match self.pipeline_name(s.pipeline_id.as_ref()) {
                Some(p) => format!("Describe the task for {p}…"),
                None => "Type /run <pipeline> <task>…".into(),
            },
        };
        text.into()
    }

    pub(super) fn render_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let s = self.settings();
        let status = self.task_status();
        let running = status == Some(Status::Running);
        let waiting = status == Some(Status::Waiting);
        let text = self.composer.read(cx).value();
        let suggestions = self.suggestions(&text);
        let suggest_ix = self.suggest_ix.min(suggestions.len().saturating_sub(1));

        // Where the next message goes, when that isn't a fresh reply.
        let hint: Option<(Hsla, &str)> = if waiting || self.feedback {
            Some((
                theme::WARNING,
                "A plan waits for you · your message goes to it as feedback",
            ))
        } else if running {
            Some((
                theme::INFO_TEXT,
                "Working · your message steers it before its next step",
            ))
        } else {
            None
        };
        let images_label = (!self.attachments.is_empty()).then(|| {
            let tokens: u64 = self.attachments.iter().map(|a| a.tokens()).sum();
            let cost = state::engine(cx).config().cost(&s.model, tokens, 0);
            images_cost_label(&super::data::short_model(&s.model), tokens, cost)
        });

        let popup =
            (!suggestions.is_empty()).then(|| self.render_popup(&suggestions, suggest_ix, cx));

        let notes = (hint.is_some() || images_label.is_some()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(theme::S3)
                .px(theme::S1)
                .min_w_0()
                .when_some(hint, |d, (color, h)| {
                    d.child(
                        div()
                            .flex()
                            .flex_1()
                            .items_center()
                            .gap(theme::S1)
                            .min_w_0()
                            .text_label()
                            .text_color(color)
                            .child(icon_sized(AppIcon::Info, theme::ICON_SM).flex_none())
                            .child(div().flex_1().min_w_0().ellipsis().child(h)),
                    )
                })
                .when_some(images_label, |d, l| {
                    d.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_label()
                            .fg_muted()
                            .ellipsis()
                            .child(l),
                    )
                })
        });

        // The messages' column (same width and padding), so the box lines up with them.
        let inner = div()
            .flex()
            .flex_col()
            .gap(theme::S2)
            .w(super::COLUMN_W)
            .max_w_full()
            .px(theme::S6)
            .pt(theme::S2)
            .pb(theme::S5)
            .child(
                div()
                    .relative()
                    .key_context("ChatComposer")
                    .on_action(cx.listener(Self::on_submit))
                    .on_action(cx.listener(Self::on_suggest_up))
                    .on_action(cx.listener(Self::on_suggest_down))
                    .on_action(cx.listener(Self::on_suggest_accept))
                    .on_action(cx.listener(Self::on_dismiss))
                    .on_action(cx.listener(Self::on_paste_image))
                    // A click anywhere else closes the target menu.
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        if this.menu_open {
                            this.menu_open = false;
                            cx.notify();
                        }
                    }))
                    .child(self.render_compose_box(running || waiting, window, cx))
                    .children(popup),
            )
            .children(notes);
        div().flex_none().flex().justify_center().child(inner)
    }

    /// The popup over the message box: commands, matches, or the target menu.
    fn render_popup(
        &self,
        suggestions: &[Suggestion],
        suggest_ix: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut rows: Vec<AnyElement> = vec![];
        let mut last: Option<&str> = None;
        for (ix, sg) in suggestions.iter().enumerate() {
            if last != Some(sg.section) {
                last = Some(sg.section);
                rows.push(
                    div()
                        .px(px(10.))
                        .pt(if ix == 0 { theme::S1 } else { theme::S3 })
                        .pb(theme::S1)
                        .text_label()
                        .fg_muted()
                        .child(sg.section)
                        .into_any_element(),
                );
            }
            rows.push(
                div()
                    .id(ElementId::Name(format!("suggest-{ix}").into()))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(32.))
                    .px(px(10.))
                    .rounded(theme::RADIUS_MD)
                    .cursor_pointer()
                    .when(ix == suggest_ix, |d| d.bg(theme::SURFACE_HOVER))
                    .hover(|st| st.bg(theme::SURFACE_HOVER))
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(200.))
                            .ellipsis()
                            .when(sg.label.starts_with(['/', '@']), |d| d.text_mono())
                            .fg()
                            .child(sg.label.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_label()
                            .fg_muted()
                            .ellipsis()
                            .child(sg.detail.clone()),
                    )
                    .when(sg.current, |d| {
                        d.child(
                            icon_sized(AppIcon::Check, theme::ICON_SM)
                                .flex_none()
                                .text_color(theme::ACCENT),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.accept_suggestion(ix, window, cx)
                    }))
                    .into_any_element(),
            );
        }
        // Anchored to the top edge of the message box, growing upwards.
        div()
            .absolute()
            .bottom(relative(1.))
            .left_0()
            .pb(px(6.))
            .child(
                div()
                    .id("chat-suggest")
                    .w(px(440.))
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .track_scroll(&self.menu_scroll)
                    .flex()
                    .flex_col()
                    .p(theme::S1)
                    .rounded(theme::RADIUS_LG)
                    .border_1()
                    .border_color(theme::LINE_STRONG)
                    .bg(theme::SURFACE_RAISED)
                    .shadow_lg()
                    .children(rows)
                    .with_animation(
                        "suggest-in",
                        Animation::new(theme::DUR_ENTER).with_easing(theme::ease_out),
                        |d, t| d.opacity(t).mt(px(4.) * (1.0 - t)),
                    ),
            )
    }

    /// Who answers: the model, the orchestrator, an agent (or a pipeline, for chats that
    /// were started in pipeline mode). Opens the target menu.
    fn target_chip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.settings();
        let model = super::data::short_model(&s.model);
        let (icon, label) = match s.mode {
            ChatMode::Direct => (
                AppIcon::Sparkles,
                if model.is_empty() {
                    "Pick a model".to_string()
                } else {
                    model
                },
            ),
            ChatMode::Agent => (
                AppIcon::Bot,
                self.agent_name(s.agent_id.as_ref())
                    .unwrap_or("Pick an agent")
                    .to_string(),
            ),
            ChatMode::Orchestrator => (
                AppIcon::Workflow,
                if model.is_empty() {
                    "Orchestrator".to_string()
                } else {
                    format!("Orchestrator · {model}")
                },
            ),
            ChatMode::Pipeline => (
                AppIcon::Play,
                self.pipeline_name(s.pipeline_id.as_ref())
                    .unwrap_or("Pipeline")
                    .to_string(),
            ),
        };
        chip("chat-target", self.menu_open)
            .tooltip(|window, cx| {
                Tooltip::new("Who answers: a model, the orchestrator or an agent").build(window, cx)
            })
            .child(icon_sized(icon, theme::ICON_SM).flex_none())
            .child(div().min_w_0().max_w(px(220.)).ellipsis().child(label))
            .child(
                icon_sized(AppIcon::ChevronDown, px(12.))
                    .flex_none()
                    .text_color(theme::TEXT_MUTED),
            )
            .on_click(cx.listener(|this, _, window, cx| this.toggle_menu(window, cx)))
    }

    /// The folder agents work in: picks one with the system dialog; × clears it.
    fn folder_chip(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let s = self.settings();
        if s.mode == ChatMode::Pipeline {
            return None;
        }
        let cwd = s.cwd.filter(|c| !c.is_empty());
        let invalid = cwd.is_some() && self.cwd_valid == Some(false);
        let tip: SharedString = match (&cwd, self.cwd_valid) {
            (None, _) => "No folder: it can't read or change files. Click to choose one".into(),
            (Some(c), Some(false)) => format!("{c} · not a folder on this machine").into(),
            (Some(c), _) => format!("{c} · click to change").into(),
        };
        let label = cwd
            .as_deref()
            .map(commands::folder_name)
            .unwrap_or_else(|| "No folder".into());
        Some(
            chip("chat-folder", false)
                .when(cwd.is_none(), |d| d.text_color(theme::TEXT_MUTED))
                .when(invalid, |d| d.text_color(theme::DANGER))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(
                    icon_sized(
                        if invalid {
                            AppIcon::Alert
                        } else {
                            AppIcon::Folder
                        },
                        theme::ICON_SM,
                    )
                    .flex_none(),
                )
                .child(div().min_w_0().max_w(px(180.)).ellipsis().child(label))
                .when(cwd.is_some(), |d| {
                    d.child(
                        div()
                            .id("chat-folder-x")
                            .flex_none()
                            .size(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme::RADIUS_SM)
                            .text_color(theme::TEXT_MUTED)
                            .hover(|s| s.bg(theme::SURFACE_HOVER).text_color(theme::TEXT))
                            .child(icon_sized(AppIcon::X, px(11.)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.change_settings(|s| s.cwd = None, cx);
                            })),
                    )
                })
                .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
        )
    }

    /// The message box: image tray, text, and the bar with "Add image", the chips and Send.
    fn render_compose_box(
        &mut self,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let focused = self.composer.focus_handle(cx).is_focused(window);
        let n = self.attachments.len();
        let free = self.free_slots();
        let tokens: u64 = self.attachments.iter().map(|a| a.tokens()).sum();
        let has_input =
            !self.composer.read(cx).value().trim().is_empty() || !self.attachments.is_empty();
        let mod_key = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };

        let tray = (n > 0).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .px(px(12.))
                .pt(px(10.))
                .pb(px(2.))
                .children(self.attachments.iter().map(|a| {
                    let path = a.path.clone();
                    let label = format!("Remove {}", a.name);
                    div()
                        .id(eid("att", &a.path))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .w(px(136.))
                        .child(
                            div()
                                .relative()
                                .h(px(84.))
                                .border_1()
                                .border_color(theme::LINE_STRONG)
                                .rounded(theme::RADIUS_MD)
                                .bg(theme::BG)
                                .overflow_hidden()
                                .child(
                                    img(PathBuf::from(&a.path))
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(4.))
                                        .bottom(px(4.))
                                        .h(px(18.))
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .rounded(theme::RADIUS_SM)
                                        .bg(theme::SCRIM)
                                        .text_color(theme::TEXT_SECONDARY)
                                        .text_mono_sm()
                                        .child(format!("{}×{}", a.width, a.height)),
                                )
                                .child(
                                    div()
                                        .id(eid("att-x", &a.path))
                                        .absolute()
                                        .top(px(4.))
                                        .right(px(4.))
                                        .size(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(theme::RADIUS_SM)
                                        .bg(theme::SCRIM)
                                        .text_color(theme::TEXT)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(theme::SURFACE_HOVER))
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(label.clone()).build(window, cx)
                                        })
                                        .child(icon_sized(AppIcon::X, px(12.)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_attachment(&path, cx)
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .overflow_hidden()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .ellipsis()
                                        .text_color(theme::TEXT)
                                        .child(a.name.clone()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .whitespace_nowrap()
                                        .text_color(theme::TEXT_MUTED)
                                        .child(attachment_meta(a)),
                                ),
                        )
                        .with_animation(
                            eid("att-in", &a.path),
                            Animation::new(theme::DUR_ENTER).with_easing(theme::ease_out),
                            |d, t| d.opacity(t).mt(px(6.) * (1.0 - t)),
                        )
                }))
                .when(free > 0, |d| {
                    d.child(
                        div()
                            .id("chat-drop")
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(4.))
                            .w(px(136.))
                            .h(px(84.))
                            .px(px(4.))
                            .border_1()
                            .border_dashed()
                            .border_color(theme::LINE_STRONG)
                            .rounded(theme::RADIUS_MD)
                            .text_color(theme::TEXT_MUTED)
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_center()
                            .cursor_pointer()
                            .hover(|s| {
                                s.border_color(theme::ACCENT_RING)
                                    .text_color(theme::TEXT_SECONDARY)
                                    .bg(theme::ACCENT_GLOW)
                            })
                            .tooltip(|window, cx| Tooltip::new("Add an image").build(window, cx))
                            // Three short lines that fit the 136px tile even with "Ctrl"
                            // (one line of "Drop or paste Ctrl V" ran past the border).
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .max_w_full()
                                    .child(icon_sized(AppIcon::Image, theme::ICON_SM).flex_none())
                                    .child(div().min_w_0().ellipsis().child("Drop or paste")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .max_w_full()
                                    .child(kbd(mod_key))
                                    .child(kbd("V"))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .ellipsis()
                                            .text_color(theme::TEXT_DISABLED)
                                            .child(format!("· {free} more")),
                                    ),
                            )
                            .child(
                                div()
                                    .max_w_full()
                                    .ellipsis()
                                    .text_color(theme::TEXT_DISABLED)
                                    .child("PNG, JPG, WebP"),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                    )
                })
        });
        let cbar = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(6.))
            .pb(px(6.))
            .child(
                IconButton::new("chat-add-image", AppIcon::Image)
                    .small()
                    .disabled(free == 0)
                    .tooltip("Add images: PNG, JPG or WebP (or paste, or drop)")
                    .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
            )
            .child(self.target_chip(cx))
            .children(self.folder_chip(cx))
            .child(div().flex_1().min_w(px(8.)))
            .when(n > 0, |d| {
                d.child(
                    div()
                        .min_w_0()
                        .ellipsis()
                        .text_label()
                        .fg_muted()
                        .child(images_summary(n, tokens)),
                )
            })
            .when(busy, |d| {
                d.child(
                    Button::new("chat-stop", "Stop")
                        .danger()
                        .small()
                        .tooltip("Cancel this chat's task and its sub-agents")
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                )
            })
            .when(!busy || has_input, |d| {
                d.child(
                    IconButton::new("chat-send", AppIcon::Send)
                        .small()
                        .variant(ButtonVariant::Primary)
                        .disabled(!has_input)
                        .tooltip(if busy {
                            "Send to it (Enter)"
                        } else {
                            "Send (Enter) · Shift+Enter adds a line"
                        })
                        .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                )
            });

        div()
            .flex()
            .flex_col()
            .border_1()
            .border_color(if focused {
                theme::ACCENT_RING
            } else {
                theme::LINE_STRONG
            })
            .rounded(theme::RADIUS_LG)
            .bg(theme::SURFACE_RAISED)
            .shadow_sm()
            .drag_over::<ExternalPaths>(|s, _, _, _| {
                s.border_color(theme::ACCENT_RING).bg(theme::ACCENT_GLOW)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_files(paths.paths().to_vec(), cx)
            }))
            .children(tray)
            .child(ui::input::composer_field_bare(&self.composer))
            .child(cbar)
    }
}

/// A small pill button in the composer bar.
fn chip(id: &'static str, open: bool) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(theme::S2)
        .rounded(theme::RADIUS_MD)
        .text_label()
        .fg_secondary()
        .cursor_pointer()
        .when(open, |d| d.bg(theme::SURFACE_HOVER).text_color(theme::TEXT))
        .hover(|s| s.bg(theme::SURFACE_HOVER).text_color(theme::TEXT))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn att(w: u32, h: u32, pasted: bool) -> Attachment {
        Attachment {
            path: "/tmp/a.png".into(),
            name: "a.png".into(),
            mime: "image/png".into(),
            width: w,
            height: h,
            pasted,
        }
    }

    #[test]
    fn formats_token_counts() {
        assert_eq!(tokens_short(1), "1");
        assert_eq!(tokens_short(850), "850");
        assert_eq!(tokens_short(999), "999");
        assert_eq!(tokens_short(1000), "1k");
        assert_eq!(tokens_short(1365), "1.4k");
        assert_eq!(tokens_short(800), "800");
        assert_eq!(tokens_short(2200), "2.2k");
        assert_eq!(tokens_short(9990), "10k");
        assert_eq!(tokens_short(12_400), "12k");
    }

    #[test]
    fn labels_attachments() {
        // 1280×800 → 1365 tokens.
        assert_eq!(attachment_meta(&att(1280, 800, false)), "≈ 1.4k");
        assert_eq!(attachment_meta(&att(980, 620, true)), "pasted · ≈ 810");
        assert_eq!(images_summary(1, 1365), "1 image · ≈ 1.4k tokens");
        assert_eq!(images_summary(2, 2200), "2 images · ≈ 2.2k tokens");
    }

    #[test]
    fn counts_free_slots_and_plurals() {
        assert_eq!(remaining_slots(0), 5);
        assert_eq!(remaining_slots(2), 3);
        assert_eq!(remaining_slots(9), 0);
        assert_eq!(count_noun(1, "screenshot"), "1 screenshot");
        assert_eq!(count_noun(3, "screenshot"), "3 screenshots");
    }

    #[test]
    fn labels_image_cost() {
        assert_eq!(
            images_cost_label("Opus 5.5", 2200, 0.0165),
            "Opus 5.5 · images ≈ $0.02 per reply"
        );
        assert_eq!(
            images_cost_label("Opus 5.5", 100, 0.001),
            "Opus 5.5 · images under $0.01 per reply"
        );
        assert_eq!(
            images_cost_label("", 1365, 0.0),
            "≈ 1.4k tokens of images per reply"
        );
    }
}
