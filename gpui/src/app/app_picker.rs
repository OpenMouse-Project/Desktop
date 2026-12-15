//! The panel for adding a custom profile: what is open right now, with icons,
//! kept up to date while it shows. Browsing for a file is the fallback.

use super::*;
use crate::games::running_apps::{self, RunningApp};

/// How often the list is read again while the panel is open.
const REFRESH: Duration = Duration::from_secs(2);

pub(super) struct AppPicker {
    /// `None` until the first read lands.
    apps: Option<Vec<RunningApp>>,
    /// Tells a reopened panel's refresh loop from an earlier one.
    round: u64,
}

impl AppView {
    pub(super) fn open_app_picker(&mut self, cx: &mut Context<Self>) {
        self.picker_round += 1;
        let round = self.picker_round;
        self.app_picker = Some(AppPicker { apps: None, round });
        cx.notify();
        cx.spawn(async move |view, cx| loop {
            let apps = cx.background_executor().spawn(async { running_apps::list() }).await;
            let open = view.update(cx, |view: &mut Self, cx| {
                let Some(picker) = view.app_picker.as_mut().filter(|p| p.round == round) else {
                    return false;
                };
                if picker.apps.as_ref() != Some(&apps) {
                    picker.apps = Some(apps);
                    cx.notify();
                }
                true
            });
            if !matches!(open, Ok(true)) {
                return;
            }
            cx.background_executor().timer(REFRESH).await;
        })
        .detach();
    }

    fn close_app_picker(&mut self, cx: &mut Context<Self>) {
        self.app_picker = None;
        cx.notify();
    }

    /// The listed game or app a program already belongs to.
    fn listed_as(&self, app: &RunningApp) -> bool {
        matches!(
            crate::games::custom::entry_for(&app.path, &self.games, cfg!(windows)),
            Err(crate::games::custom::AddError::AlreadyListed(_))
        )
    }

    fn render_app_row(&self, index: usize, app: &RunningApp, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let icon = match &app.icon {
            Some(path) => img(path.clone()).size(px(32.)).flex_none().into_any_element(),
            None => div()
                .size(px(32.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(cx.theme().radius)
                .bg(Hsla { a: 0.08, ..fg })
                .child(Icon::new(IconName::AppWindow).size(px(18.)).text_color(muted))
                .into_any_element(),
        };
        let picked = app.clone();
        h_flex()
            .id(("running-app", index))
            .gap_3()
            .items_center()
            .p_2()
            .rounded(cx.theme().radius)
            .cursor_pointer()
            .hover(move |row| row.bg(Hsla { a: 0.08, ..fg }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.close_app_picker(cx);
                this.add_custom_game(&picked.path, Some(&picked.name), cx);
            }))
            .child(icon)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(app.name.clone()))
                    .children(
                        (!app.title.is_empty())
                            .then(|| div().text_xs().text_color(muted).truncate().child(app.title.clone())),
                    ),
            )
            .children(self.listed_as(app).then(|| Tag::secondary().small().child(crate::i18n::t("In your list"))))
            .into_any_element()
    }

    pub(super) fn render_app_picker(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.app_picker.as_ref()?;
        let muted = cx.theme().muted_foreground;
        let note = |text: &'static str| div().p_3().text_sm().text_color(muted).child(crate::i18n::t(text));
        let list_height = (window.viewport_size().height.as_f32() - 260.0).clamp(160.0, 520.0);
        let mut list = div()
            .id("running-apps")
            .flex()
            .flex_col()
            .max_h(px(list_height))
            .overflow_y_scroll();
        list = match &picker.apps {
            None => list.child(note("Looking at what's open…")),
            Some(apps) if apps.is_empty() => list.child(note(
                "No open apps found. Start the one you want and it will appear here, or browse for it.",
            )),
            Some(apps) => {
                let rows: Vec<AnyElement> =
                    apps.iter().enumerate().map(|(i, app)| self.render_app_row(i, app, cx)).collect();
                list.children(rows)
            }
        };
        let footer = h_flex()
            .gap_2()
            .justify_between()
            .child(Button::new("picker-browse").ghost().label(crate::i18n::t("Browse files…")).on_click(cx.listener(
                |this, _, _, cx| {
                    this.close_app_picker(cx);
                    this.choose_custom_game(cx);
                },
            )))
            .child(
                Button::new("picker-cancel")
                    .label(crate::i18n::t("Cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_app_picker(cx))),
            );
        Some(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.55 })
                .child(
                    div()
                        .w(px(520.))
                        .max_w_full()
                        .mx_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_4()
                        .rounded_lg()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(Hsla { a: 1.0, ..cx.theme().sidebar })
                        .shadow_lg()
                        .text_color(cx.theme().foreground)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(crate::i18n::t("Add a game or app")))
                                .child(div().text_sm().text_color(muted).child(crate::i18n::t("Pick one that's open right now."))),
                        )
                        .child(list)
                        .child(footer),
                )
                .into_any_element(),
        )
    }
}
