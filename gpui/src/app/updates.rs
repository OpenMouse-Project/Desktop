//! The update check and the Updates page.

use super::*;
use futures::StreamExt as _;

/// Rows above the releases on the Updates page: heading, version card, notes title.
pub(super) const UPDATES_LEADING_ROWS: usize = 3;

/// In-app update download/install lifecycle.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum UpdateState {
    #[default]
    Idle,
    Downloading { downloaded: u64, total: Option<u64> },
    Verifying,
    Installing,
    Failed(String),
}

/// Where the Settings > Update channel switch is. Only `Fetching` and the
/// install states in [`UpdateState`] make the row busy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ChannelSwitch {
    #[default]
    Idle,
    /// The user picked this channel and is being asked to confirm.
    Confirming(crate::channel::Channel),
    /// Asking GitHub for the target channel's `latest.json`.
    Fetching,
}

impl UpdateState {
    /// A download, verification or installer launch is in flight.
    pub(super) fn is_busy(&self) -> bool {
        matches!(self, UpdateState::Downloading { .. } | UpdateState::Verifying | UpdateState::Installing)
    }
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// The live download / verify / install readout, shared by the Updates page and
/// the Settings > Update channel row. `None` while idle. Callers add their own
/// spacing.
pub(super) fn render_update_progress(state: &UpdateState, fg: Hsla, muted: Hsla, accent: Hsla, danger: Hsla) -> Option<AnyElement> {
    match state {
        UpdateState::Downloading { downloaded, total } => {
            let frac = total
                .filter(|&t| t > 0)
                .map(|t| (*downloaded as f32 / t as f32).clamp(0.0, 1.0));
            let label = match *total {
                Some(t) if t > 0 => crate::i18n::tf(
                    "Downloading… {downloaded} / {total} ({percent}%)",
                    &[
                        ("downloaded", &format_mb(*downloaded)),
                        ("total", &format_mb(t)),
                        ("percent", &format!("{:.0}", frac.unwrap_or(0.0) * 100.0)),
                    ],
                ),
                _ => crate::i18n::tf("Downloading… {downloaded}", &[("downloaded", &format_mb(*downloaded))]),
            };
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().text_color(muted).child(label))
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(Hsla { a: 0.14, ..fg })
                            .child(div().h_full().w(relative(frac.unwrap_or(0.25))).rounded_full().bg(accent)),
                    )
                    .into_any_element(),
            )
        }
        UpdateState::Verifying => Some(
            div()
                .text_xs()
                .text_color(accent)
                .child(crate::i18n::t("Verifying SHA-256 checksum…"))
                .into_any_element(),
        ),
        UpdateState::Installing => Some(
            div()
                .text_xs()
                .text_color(accent)
                .child(crate::i18n::t("Launching installer and restarting…"))
                .into_any_element(),
        ),
        UpdateState::Failed(err) => Some(
            div()
                .text_xs()
                .text_color(danger)
                .child(crate::i18n::lookup(err).map(str::to_string).unwrap_or_else(|| err.clone()))
                .into_any_element(),
        ),
        UpdateState::Idle => None,
    }
}

/// Colours a list row needs, copied into the list's `'static` render closure.
#[derive(Clone, Copy)]
pub(super) struct PageColors {
    pub(super) fg: Hsla,
    pub(super) muted: Hsla,
    pub(super) accent: Hsla,
    pub(super) border: Hsla,
    pub(super) surface: Hsla,
}

/// One release on the Updates page, as a card; the running version is tinted.
/// The list is virtualized, so only the rows in view are ever laid out.
pub(super) fn release_row(entry: &crate::changelog::Entry, current: bool, c: PageColors) -> AnyElement {
    use crate::changelog::{display_date, grouped_by_platform, Kind};
    let sections = grouped_by_platform(entry);
    let mut changes = div().flex().flex_col().gap_4().flex_1().min_w_0();
    for (idx, section) in sections.into_iter().enumerate() {
        let mut section_el = div().flex().flex_col().gap_2p5();
        if idx > 0 {
            section_el = section_el.pt_3().border_t_1().border_color(Hsla { a: 0.35, ..c.border });
        }
        if let Some(platform_label) = section.label {
            section_el = section_el.child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.muted)
                    .child(crate::i18n::lookup(&platform_label).map(str::to_string).unwrap_or(platform_label)),
            );
        }
        for (kind, lines) in section.groups {
            let (label, tone) = match kind {
                Some(Kind::New) => ("New", c.accent),
                Some(Kind::Improved) => ("Improved", c.accent),
                Some(Kind::Fixed) => ("Fixed", c.muted),
                None => ("Changes", c.muted),
            };
            // The badge's dot and fill take the tone; its text stays readable.
            let mut group = div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(div().flex().child(accent_badge(label, tone, c.fg)));
            for line in lines {
                group = group.child(
                    h_flex()
                        .gap_2p5()
                        .items_start()
                        .child(div().mt(px(7.)).size(px(4.)).flex_none().rounded_full().bg(Hsla { a: 0.7, ..tone }))
                        .child(div().flex_1().min_w_0().text_sm().line_height(relative(1.45)).text_color(c.fg).child(line.to_string())),
                );
            }
            section_el = section_el.child(group);
        }
        changes = changes.child(section_el);
    }
    h_flex()
        .gap_6()
        .items_start()
        .p_5()
        .rounded_xl()
        .border_1()
        .border_color(if current { Hsla { a: 0.45, ..c.accent } } else { c.border })
        .bg(c.surface)
        .child(
            div()
                .w(px(120.))
                .flex_none()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(if current { c.accent } else { c.fg })
                        .child(format!("v{}", entry.version)),
                )
                .child(div().text_xs().text_color(c.muted).child(display_date(&entry.date)))
                .children(current.then(|| div().text_xs().font_weight(FontWeight::MEDIUM).text_color(c.accent).child(crate::i18n::t("Installed")))),
        )
        .child(changes)
        .into_any_element()
}

impl AppView {
    pub fn auto_check_updates_enabled(&self) -> bool {
        self.settings.auto_check_updates
    }

    /// The channel the user follows for updates (the build's own channel,
    /// unless a switch is in progress).
    pub fn update_channel(&self) -> crate::channel::Channel {
        self.settings.update_channel
    }

    /// Startup: settle a channel switch that was in flight when the app last
    /// quit, and tell the user whether it took.
    pub(super) fn reconcile_update_channel(&mut self, cx: &mut Context<Self>) {
        use crate::settings::ChannelReconcile;
        match self.settings.reconcile_channel(crate::channel::BUILD_CHANNEL) {
            ChannelReconcile::None => {}
            ChannelReconcile::Completed(channel) => {
                crate::logging::log(&format!("[update] switched to the {} channel", channel.as_str()));
                self.show_toast(
                    crate::i18n::tf("Switched to the {channel} channel.", &[("channel", crate::i18n::t(channel.label()))]),
                    false,
                    cx,
                );
            }
            ChannelReconcile::Failed(target) => {
                crate::logging::log(&format!(
                    "[update] switch to the {} channel did not complete; still on {}",
                    target.as_str(),
                    crate::channel::BUILD_CHANNEL.as_str()
                ));
                self.show_toast(
                    crate::i18n::tf(
                        "Couldn't switch to the {channel} channel. You're still on {current}.",
                        &[
                            ("channel", crate::i18n::t(target.label())),
                            ("current", crate::i18n::t(crate::channel::BUILD_CHANNEL.label())),
                        ],
                    ),
                    true,
                    cx,
                );
            }
        }
    }

    /// Forgets a half-finished channel switch (nothing was installed).
    fn clear_pending_channel_switch(&mut self) {
        if self.settings.channel_switch_pending.take().is_some() {
            self.settings.save();
        }
        self.channel_switch = ChannelSwitch::Idle;
    }

    /// An install attempt ended in `err`: show it and drop any pending switch.
    fn fail_update(&mut self, err: String, cx: &mut Context<Self>) {
        self.clear_pending_channel_switch();
        self.update_state = UpdateState::Failed(err.clone());
        self.show_toast(err, true, cx);
        cx.notify();
    }

    /// Settings > Update channel: fetches the target channel's latest release
    /// and, if there is one, installs it. The pending switch is saved first so
    /// the next boot can tell whether it took.
    pub(super) fn request_channel_switch(&mut self, target: crate::channel::Channel, cx: &mut Context<Self>) {
        if self.update_state.is_busy() || self.channel_switch == ChannelSwitch::Fetching {
            return;
        }
        if matches!(self.update_state, UpdateState::Failed(_)) {
            self.update_state = UpdateState::Idle;
        }
        crate::logging::log(&format!("[update] channel switch to {} requested", target.as_str()));
        self.channel_switch = ChannelSwitch::Fetching;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx.background_executor().spawn(async move { crate::update_check::request_latest(target) }).await;
            let _ = view.update(cx, |v: &mut Self, cx| match result {
                Ok(info) => {
                    v.settings.channel_switch_pending = Some(target);
                    v.settings.save();
                    v.channel_switch = ChannelSwitch::Idle;
                    v.update_available = Some(info.clone());
                    v.start_install(info, cx);
                }
                Err(err) => {
                    crate::logging::log(&format!("[update] channel switch fetch failed: {err}"));
                    v.channel_switch = ChannelSwitch::Idle;
                    v.update_state = UpdateState::Failed(err.clone());
                    v.show_toast(err, true, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Downloads the installer for `update_available`; see [`Self::start_install`].
    pub(super) fn download_and_install_update(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self.update_available.clone() else { return };
        self.start_install(info, cx);
    }

    /// Downloads the installer for `info`, streams progress to the UI,
    /// verifies its SHA-256, launches it in `--update` mode, and quits so the
    /// installer can replace the binary and relaunch the app.
    pub(super) fn start_install(&mut self, info: crate::update_check::UpdateInfo, cx: &mut Context<Self>) {
        if self.update_state.is_busy() {
            return;
        }
        let Some(asset) = info.current_platform_asset().cloned() else {
            if self.settings.channel_switch_pending.is_some() {
                self.fail_update(crate::i18n::t("No installer is published for this platform yet.").to_string(), cx);
            } else {
                cx.open_url(info.resolved_channel().release_page_url());
            }
            return;
        };
        let version = info.version.clone();
        self.update_state = UpdateState::Downloading { downloaded: 0, total: asset.size };
        cx.notify();

        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let (done_tx, done_rx) = futures::channel::oneshot::channel();
        std::thread::Builder::new()
            .name("update-download".into())
            .spawn(move || {
                let result = crate::update_check::download_and_verify(&version, &asset, |progress| {
                    let _ = tx.unbounded_send(progress);
                });
                let _ = done_tx.send(result);
            })
            .ok();

        cx.spawn(async move |view, cx| {
            while let Some(progress) = rx.next().await {
                let state = match progress {
                    crate::update_check::DownloadProgress::Downloading { downloaded, total } => {
                        UpdateState::Downloading { downloaded, total }
                    }
                    crate::update_check::DownloadProgress::Verifying => UpdateState::Verifying,
                };
                if view
                    .update(cx, |v: &mut Self, cx| {
                        v.update_state = state;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = done_rx.await.unwrap_or_else(|_| Err("Download stopped unexpectedly.".into()));
            let _ = view.update(cx, |v: &mut Self, cx| match result {
                Ok(installer_path) => {
                    v.update_state = UpdateState::Installing;
                    cx.notify();
                    match crate::update_check::launch_installer(&installer_path) {
                        Ok(()) => {
                            crate::logging::log("[update] installer launched, quitting app to apply update");
                            cx.quit();
                        }
                        Err(err) => v.fail_update(err, cx),
                    }
                }
                Err(err) => v.fail_update(err, cx),
            });
        })
        .detach();
    }

    /// Update watcher callback: a `latest.json` fetch landed, from either the
    /// background poll or the manual "Check for updates" button. Stores the
    /// result and, if it's newer than `APP_VERSION` and this version hasn't
    /// already been nagged about, toasts once (mirrors
    /// `runUpdateCheck`/`notifiedVersion` in `src/lib/update-check.ts`).
    pub fn note_update_available(&mut self, info: crate::update_check::UpdateInfo, cx: &mut Context<Self>) {
        if std::env::var_os("OPENMOUSE_MOCK_UPDATE").is_some_and(|v| !v.is_empty()) {
            return;
        }
        let channel = self.update_channel();
        // A check that started before the channel was switched lands late.
        if info.resolved_channel() != channel {
            return;
        }
        let is_new = crate::update_check::is_update(
            crate::channel::BUILD_CHANNEL,
            channel,
            APP_VERSION,
            crate::channel::build_id(),
            &info,
        );
        if is_new && self.update_available.as_ref().map(|u| u.version.as_str()) != Some(info.version.as_str()) {
            crate::logging::log(&format!("[update] update available: v{APP_VERSION} -> v{}", info.version));
        }
        let should_toast = is_new
            && self.settings.last_notified_update_version.as_deref() != Some(info.version.as_str());
        if matches!(self.update_state, UpdateState::Failed(_))
            && self.update_available.as_ref().map(|u| u.version.as_str()) != Some(info.version.as_str())
        {
            self.update_state = UpdateState::Idle;
        }
        self.update_available = is_new.then(|| info.clone());
        if should_toast {
            self.settings.last_notified_update_version = Some(info.version.clone());
            self.settings.save();
            self.show_toast(crate::i18n::tf("OpenMouse Desktop v{version} is available - see Updates.", &[("version", &info.version)]), false, cx);
        }
        cx.notify();
    }

    /// "Check for updates" button: runs a check right now (not waiting for
    /// the next background-poll tick) and always surfaces *something* -
    /// "up to date" included - since the user explicitly asked.
    pub(super) fn check_for_updates_now(&mut self, cx: &mut Context<Self>) {
        if self.checking_for_updates {
            return;
        }
        crate::logging::log("[update] manual check requested");
        self.checking_for_updates = true;
        cx.notify();
        let channel = self.update_channel();
        cx.spawn(async move |view, cx| {
            let info = cx.background_executor().spawn(async move { crate::update_check::fetch_latest(channel) }).await;
            let _ = view.update(cx, |view, cx| {
                view.checking_for_updates = false;
                match info {
                    // A manual click always wants an answer, even "nothing to
                    // report" - `note_update_available` itself stays silent
                    // once a version's already been nagged about.
                    Some(info)
                        if !crate::update_check::is_update(
                            crate::channel::BUILD_CHANNEL,
                            channel,
                            APP_VERSION,
                            crate::channel::build_id(),
                            &info,
                        ) =>
                    {
                        view.note_update_available(info, cx);
                        view.show_toast(crate::i18n::t("You're up to date."), false, cx);
                    }
                    Some(info) => view.note_update_available(info, cx),
                    None => view.show_toast(crate::i18n::t("Couldn't check for updates - check your connection."), true, cx),
                }
            });
        })
        .detach();
    }

    /// Custom titlebar content mirroring `TitleBar.tsx`: app name plus a
    /// version·stage badge. Dragging, double-click zoom, and the
    /// min/max/close buttons stay owned by Kit's `TitleBar`; this only
    /// supplies the branded row inside it.
    /// Updates: this version, and the release notes as a timeline (version and
    /// date on the left, changes grouped under New / Improved / Fixed on the
    /// right). One virtualized list, so only the rows on screen are built - the
    /// page used to rebuild every release on each scroll tick and pinned a core.
    pub(super) fn render_updates(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = PageColors {
            fg: cx.theme().foreground,
            muted: cx.theme().muted_foreground,
            accent: cx.theme().primary,
            border: Hsla { a: 0.65, ..cx.theme().border },
            surface: cx.theme().sidebar,
        };
        let checking = self.checking_for_updates;
        let on_click = cx.listener(|this, _, _, cx| this.check_for_updates_now(cx));
        let check_button = Button::new("check-updates")
            .compact()
            .label(crate::i18n::t("Check for updates"))
            .loading(checking)
            .disabled(checking)
            .on_click(on_click)
            .into_any_element();
        let mut check_button = Some(check_button);
        let mut update_section = self.update_available.as_ref().map(|info| {
            let notes = info.notes.clone().unwrap_or_default();
            let has_asset = info.current_platform_asset().is_some();
            let state = self.update_state.clone();
            let busy = matches!(
                state,
                UpdateState::Downloading { .. } | UpdateState::Verifying | UpdateState::Installing
            );

            let progress_ui: Option<AnyElement> =
                render_update_progress(&state, colors.fg, colors.muted, colors.accent, cx.theme().danger)
                    .map(|el| div().pt_2().child(el).into_any_element());

            let mut buttons = h_flex().gap_2().items_center().flex_none();
            if has_asset {
                let label = match &state {
                    UpdateState::Failed(_) => "Retry",
                    UpdateState::Downloading { .. } => "Downloading…",
                    UpdateState::Verifying => "Verifying…",
                    UpdateState::Installing => "Restarting…",
                    UpdateState::Idle => "Download & install",
                };
                buttons = buttons.child(
                    Button::new("install-update")
                        .primary()
                        .compact()
                        .label(crate::i18n::t(label))
                        .loading(busy)
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.download_and_install_update(cx))),
                );
            }
            let release_url = info.resolved_channel().release_page_url();
            buttons = buttons.child(
                Button::new("view-release")
                    .compact()
                    .label(crate::i18n::t("View release"))
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(release_url))),
            );

            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_4()
                .mt_4()
                .border_t_1()
                .border_color(colors.border)
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(div().size(px(8.)).rounded_full().bg(colors.accent))
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(colors.fg)
                                                .child(crate::i18n::tf("Update available: v{version}", &[("version", &info.version)])),
                                        ),
                                )
                                .children((!notes.is_empty()).then(|| div().text_xs().text_color(colors.muted).child(notes))),
                        )
                        .child(buttons),
                )
                .children(progress_ui)
                .into_any_element()
        });

        let has_update = self.update_available.is_some();
        let entries = crate::changelog::entries();
        let list_state = self.updates_list.clone();
        let stage = release_stage(APP_VERSION);
        let nightly = crate::channel::is_nightly();
        let installed_version = crate::channel::display_version(APP_VERSION);
        let version_text = format!("v{installed_version}");
        let commit = crate::channel::short_commit();
        let stage_tone = if nightly { nightly_tone() } else { colors.accent };

        list(list_state, move |ix, _window, _cx| {
            let c = colors;
            let body: AnyElement = match ix {
                0 => div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_2()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(c.fg).child(crate::i18n::t("Updates")))
                    .child(div().text_sm().text_color(c.muted).child(crate::i18n::t("Your installed version and release history")))
                    .into_any_element(),
                1 => div()
                    .flex()
                    .flex_col()
                    .p_5()
                    .mt_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(if has_update { Hsla { a: 0.55, ..c.accent } } else { c.border })
                    .bg(c.surface)
                    .child(
                        h_flex()
                            .gap_4()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(c.muted).child("OpenMouse Desktop"))
                                    .child(
                                        h_flex()
                                            .gap_2p5()
                                            .items_center()
                                            .flex_wrap()
                                            .child(
                                                div()
                                                    .text_2xl()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(c.fg)
                                                    .child(version_text.clone()),
                                            )
                                            .child(accent_badge(stage.to_string(), stage_tone, c.fg))
                                            .children(
                                                commit
                                                    .filter(|_| nightly)
                                                    .map(|sha| div().text_sm().text_color(c.muted).child(format!("· {sha}"))),
                                            ),
                                    ),
                            )
                            .children(check_button.take()),
                    )
                    .children(update_section.take())
                    .into_any_element(),
                2 => div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_6()
                    .pb_1()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(c.fg).child(crate::i18n::t("Release notes")))
                    .children(entries.is_empty().then(|| div().text_sm().text_color(c.muted).child(crate::i18n::t("No release notes yet."))))
                    .into_any_element(),
                n => match entries.get(n - UPDATES_LEADING_ROWS) {
                    Some(entry) => release_row(entry, entry.version == installed_version, c),
                    None => div().into_any_element(),
                },
            };
            div().w_full().px_6().py_1p5().child(body).into_any_element()
        })
        .size_full()
        .into_any_element()
    }
}
