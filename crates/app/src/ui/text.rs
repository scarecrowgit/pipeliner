use gpui::{
    div, px, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::text::{TextView, TextViewStyle};

use crate::theme::{self, TextStyles as _};

/// Message text: Markdown (GFM: lists, tables, code blocks, links) with app type.
/// Needs a stable, unique id per message (`("msg", &message.id)` style).
///
/// ```ignore
/// .child(ui::markdown(SharedString::from(format!("msg-{}", m.id)), m.content.clone(), window, cx))
/// ```
pub fn markdown(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> TextView {
    TextView::markdown(id, text, window, cx)
        .selectable(true)
        .w_full()
        .min_w_0()
        .h_auto()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(theme::TEXT_SECONDARY)
}

/// Plain text the user can select and copy (drag, then Ctrl+C): errors, commands, paths.
/// Monospace, wraps at spaces, keeps line breaks and indentation. A plain `div` can't be
/// selected in gpui, so anything worth copying goes through this.
pub fn selectable_text(
    id: impl Into<ElementId>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> TextView {
    TextView::markdown(id, plain_markdown(text), window, cx)
        .style(TextViewStyle {
            paragraph_gap: gpui::rems(0.),
            ..Default::default()
        })
        .selectable(true)
        .w_full()
        .min_w_0()
        .h_auto()
        .text_mono()
        .text_color(theme::TEXT_SECONDARY)
}

/// Body-styled (sans, primary color) plain text the user can select and copy: toast
/// messages, short labels. Like `selectable_text` but in the app's UI font.
pub fn selectable(
    id: impl Into<ElementId>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> TextView {
    TextView::markdown(id, plain_markdown(text), window, cx)
        .style(TextViewStyle {
            paragraph_gap: gpui::rems(0.),
            ..Default::default()
        })
        .selectable(true)
        .w_full()
        .min_w_0()
        .h_auto()
        .font_family(theme::sans())
        .text_body()
        .fg()
}

/// `text` as Markdown that renders as itself: punctuation escaped (no stray emphasis,
/// headings or links), leading spaces kept, each line its own paragraph (TextView drops
/// hard line breaks; `selectable_text` sets the paragraph gap to 0), blank lines kept.
pub fn plain_markdown(text: &str) -> String {
    text.trim_end()
        .lines()
        .map(|line| {
            let line = line.trim_end();
            if line.is_empty() {
                return "\u{a0}".to_string();
            }
            let body = line.trim_start_matches([' ', '\t']);
            let mut out = String::new();
            for ch in line[..line.len() - body.len()].chars() {
                out.push_str(if ch == '\t' {
                    "\u{a0}\u{a0}\u{a0}\u{a0}"
                } else {
                    "\u{a0}"
                });
            }
            for ch in body.replace('\t', "    ").chars() {
                if ch.is_ascii_punctuation() {
                    out.push('\\');
                }
                out.push(ch);
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Monospace block for logs, commands, tool output. Scrolls horizontally, never wraps.
#[derive(IntoElement)]
pub struct CodeBlock {
    id: ElementId,
    text: SharedString,
    max_height: Option<gpui::Pixels>,
}

impl CodeBlock {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        CodeBlock {
            id: id.into(),
            text: text.into(),
            max_height: None,
        }
    }
    /// Scroll vertically beyond this height.
    pub fn max_height(mut self, h: gpui::Pixels) -> Self {
        self.max_height = Some(h);
        self
    }
}

/// Most lines of a code block that are laid out.
const MAX_CODE_LINES: usize = 500;
/// Longest line of a code block that is laid out; minified files have lines of
/// hundreds of kilobytes, which would need an oversized text texture.
const MAX_CODE_LINE_CHARS: usize = 2000;

/// The part of `text` a code block lays out and the number of lines left out.
fn bound_code_block(text: &str) -> (String, usize) {
    let total = text.lines().count();
    let shown = text
        .lines()
        .take(MAX_CODE_LINES)
        .map(|l| match l.char_indices().nth(MAX_CODE_LINE_CHARS) {
            None => l.to_string(),
            Some((cut, _)) => {
                let rest = l[cut..].chars().count();
                format!("{} … (+{rest} chars)", &l[..cut])
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    (shown, total.saturating_sub(MAX_CODE_LINES))
}

impl RenderOnce for CodeBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (shown, omitted) = bound_code_block(&self.text);
        let mut d = div()
            .id(SharedString::from(format!("{}-scroll", self.id)))
            .w_full()
            .p(theme::S3)
            .rounded(theme::RADIUS_LG)
            .bg(theme::SURFACE)
            .border_1()
            .border_color(theme::LINE)
            .text_mono()
            .text_color(theme::TEXT_SECONDARY)
            .overflow_x_scroll();
        if let Some(h) = self.max_height {
            d = d.max_h(h).overflow_y_scroll();
        }
        d = d.child(
            div().whitespace_nowrap().child(
                selectable_text(self.id, &shown, window, cx)
                    .w_auto()
                    .h_auto(),
            ),
        );
        if omitted > 0 {
            d = d.child(
                div()
                    .font_family(theme::sans())
                    .text_label()
                    .fg_muted()
                    .child(format!("{omitted} more lines not shown")),
            );
        }
        d
    }
}

/// Text cut to at most `lines` lines, the last one ending in "…" when it doesn't fit.
///
/// gpui 0.2.2's `line_clamp` drops the extra lines without an ellipsis (it places the
/// "…" by unwrapped width, before wrapping). This measures the text at the width the
/// layout gives it (one frame late, then cached per width) and cuts it at a character
/// boundary so the ellipsis lands on the last visible line. Text styles come from the
/// parent: `div().text_label().fg_muted().child(Clamped::new(id, text, 2))`.
#[derive(IntoElement)]
pub struct Clamped {
    id: ElementId,
    text: SharedString,
    lines: usize,
}

impl Clamped {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>, lines: usize) -> Self {
        Clamped {
            id: id.into(),
            text: text.into(),
            lines: lines.max(1),
        }
    }
}

#[derive(Default)]
struct ClampState {
    /// Text and width the fit below was computed for.
    src: SharedString,
    width: Option<gpui::Pixels>,
    /// `None`: the whole text fits.
    fit: Option<SharedString>,
}

impl RenderOnce for Clamped {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, _| ClampState::default());
        let shown = {
            let s = state.read(cx);
            match (&s.fit, s.src == self.text) {
                (Some(fit), true) => fit.clone(),
                _ => self.text.clone(),
            }
        };
        let (src, n) = (self.text, self.lines);
        div()
            .relative()
            .w_full()
            .min_w_0()
            .child(
                gpui::canvas(
                    move |bounds, window, cx| {
                        let w = bounds.size.width;
                        let s = state.read(cx);
                        if s.src == src && s.width == Some(w) {
                            return;
                        }
                        let style = window.text_style();
                        let size = style.font_size.to_pixels(window.rem_size());
                        // Fit with a little slack: the "…" glyph can come from a fallback
                        // font and must not wrap onto a line the clamp then hides.
                        let fit_w = (w - gpui::px(12.)).max(gpui::px(12.));
                        let mut lines_of = |t: &str| -> usize {
                            let run = style.to_run(t.len());
                            window
                                .text_system()
                                .shape_text(
                                    SharedString::from(t.to_string()),
                                    size,
                                    &[run],
                                    Some(fit_w),
                                    None,
                                )
                                .map(|ls| ls.iter().map(|l| l.wrap_boundaries.len() + 1).sum())
                                .unwrap_or(1)
                        };
                        let fit = fit_lines(&src, n, &mut lines_of).map(SharedString::from);
                        state.update(cx, |s, cx| {
                            let changed = s.fit != fit || s.src != src;
                            s.src = src.clone();
                            s.width = Some(w);
                            s.fit = fit;
                            if changed {
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            // No ellipsis here: gpui would cut the fitted text again by unwrapped width and
            // its "…" line would then fall past the clamp. `line_clamp` is a safety net.
            .child(div().overflow_hidden().line_clamp(n).child(shown))
    }
}

/// The longest prefix of `text` (cut at a char, trailing spaces dropped) that with "…"
/// fits in `max` lines, or `None` when the whole text fits. `lines_of` measures.
pub fn fit_lines(
    text: &str,
    max: usize,
    lines_of: &mut impl FnMut(&str) -> usize,
) -> Option<String> {
    if lines_of(text) <= max {
        return None;
    }
    let cuts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let cand = |k: usize| format!("{}…", text[..cuts[k]].trim_end());
    // Largest k (chars kept) whose candidate fits; k = 0 ("…") always counts as fitting.
    let (mut lo, mut hi) = (0usize, cuts.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if lines_of(&cand(mid)) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    // Prefer ending at a word when one ends close by ("long sentence…", not "…wi…").
    let kept = &text[..cuts[lo]];
    let tail = kept.chars().rev().take(WORD_BACKTRACK).collect::<String>();
    match tail.find(char::is_whitespace) {
        Some(back) if back > 0 && lo > 0 => {
            let at = kept.len() - back;
            Some(format!("{}…", kept[..at].trim_end()))
        }
        _ => Some(cand(lo)),
    }
}

/// How many characters a clamped text gives up to end on a whole word.
const WORD_BACKTRACK: usize = 12;

#[cfg(test)]
mod clamp_tests {
    use super::fit_lines;

    /// 10 chars per line, newlines start a new line.
    fn lines(t: &str) -> usize {
        t.split('\n')
            .map(|l| l.chars().count().max(1).div_ceil(10))
            .sum()
    }

    #[test]
    fn short_text_is_left_alone() {
        assert_eq!(fit_lines("hello", 2, &mut lines), None);
    }

    #[test]
    fn long_text_ends_in_an_ellipsis_within_the_lines() {
        let t = "abcdefghij klmnopqrst uvwxyz";
        let fit = fit_lines(t, 2, &mut lines).unwrap();
        assert!(fit.ends_with('…'));
        assert_eq!(lines(&fit), 2);
        assert!(t.starts_with(fit.trim_end_matches('…')));
        // Ends on the whole word before the cut rather than mid-word.
        assert_eq!(fit, "abcdefghij…");
    }

    #[test]
    fn long_words_are_cut_mid_word() {
        let fit = fit_lines("abcdefghijklmnopqrstuvwxyz0123456789", 2, &mut lines).unwrap();
        assert_eq!(fit, "abcdefghijklmnopqrs…");
    }

    #[test]
    fn newlines_count_as_lines() {
        let fit = fit_lines("one\ntwo\nthree", 2, &mut lines).unwrap();
        assert_eq!(fit, "one\ntwo…");
    }
}

#[cfg(test)]
mod plain_markdown_tests {
    use super::plain_markdown;

    #[test]
    fn markdown_syntax_is_escaped_and_lines_kept() {
        let md = plain_markdown("# not a heading\n  gh pr checkout 29 && git merge *main*\n\nnext");
        assert_eq!(
            md,
            "\\# not a heading\n\n\u{a0}\u{a0}gh pr checkout 29 \\&\\& git merge \\*main\\*\n\n\u{a0}\n\nnext"
        );
    }

    #[test]
    fn trailing_blank_lines_add_nothing() {
        assert_eq!(plain_markdown("a\n\n"), "a");
    }

    #[test]
    fn indentation_becomes_non_breaking_spaces() {
        assert_eq!(plain_markdown("  a"), "\u{a0}\u{a0}a");
        assert_eq!(plain_markdown("\ta"), "\u{a0}\u{a0}\u{a0}\u{a0}a");
    }

    #[test]
    fn punctuation_is_escaped() {
        assert_eq!(plain_markdown("a_b [c](d)"), "a\\_b \\[c\\]\\(d\\)");
    }

    #[test]
    fn empty_lines_are_kept() {
        assert_eq!(plain_markdown("a\n\nb"), "a\n\n\u{a0}\n\nb");
    }

    #[test]
    fn inner_tabs_become_spaces() {
        assert_eq!(plain_markdown("a\tb"), "a    b");
    }
}

#[cfg(test)]
mod code_block_tests {
    use super::{bound_code_block, MAX_CODE_LINES, MAX_CODE_LINE_CHARS};

    #[test]
    fn short_text_is_unchanged() {
        assert_eq!(bound_code_block("a\nb"), ("a\nb".to_string(), 0));
    }

    #[test]
    fn lines_are_capped() {
        let text = (0..MAX_CODE_LINES + 7)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let (shown, omitted) = bound_code_block(&text);
        assert_eq!(shown.lines().count(), MAX_CODE_LINES);
        assert_eq!(omitted, 7);
    }

    #[test]
    fn long_lines_are_clipped() {
        let text = "x".repeat(MAX_CODE_LINE_CHARS + 30);
        let (shown, omitted) = bound_code_block(&text);
        assert_eq!(omitted, 0);
        assert!(shown.starts_with(&"x".repeat(MAX_CODE_LINE_CHARS)));
        assert!(shown.ends_with(" … (+30 chars)"), "{shown}");
    }
}
