//! System tab, the profile and file libraries, and the utility's pop-up
//! windows (shown as sheets).

use super::*;
use openmouse_goxlr::ipc::{DaemonCommand, PathTypes, UpdateState};

const UPDATE_STEPS: [&str; 8] =
    ["Starting", "Manifest", "Download", "ClearNVR", "UploadFirmware", "ValidateUpload", "HardwareValidate", "HardwareWrite"];

fn version(value: Option<&VersionNumber>) -> String {
    value.map_or("-".to_string(), |v| v.to_string())
}

fn open_folder(id: &'static str, label: &'static str, path: PathTypes, cx: &mut Context<GoxlrPanel>) -> Stateful<Div> {
    gx_button(id, label, false, cx).on_click(cx.listener(move |this, _, _, cx| {
        this.request(vec![DaemonRequest::Daemon(DaemonCommand::OpenPath(path.clone()))], cx)
    }))
}

/// Firmware update progress for one serial; also shown while the device is
/// away mid-flash.
pub(super) fn firmware_progress(p: &GoxlrPanel, serial: &str, status: &DaemonStatus, cx: &mut Context<GoxlrPanel>) -> Div {
    let Some(update) = status.firmware.get(serial) else { return div() };
    let serial = serial.to_string();
    let request = |id: &'static str, label: &'static str, next: DaemonRequest, cx: &mut Context<GoxlrPanel>| {
        gx_button(id, label, false, cx).on_click(cx.listener(move |this, _, _, cx| this.request(vec![next.clone()], cx)))
    };
    let dismiss = request("fw-dismiss", "Dismiss", DaemonRequest::ClearFirmwareState(serial.clone()), cx);
    let (text, actions) = match &update.state {
        UpdateState::Pause(info) => (
            format!("The downloaded firmware {} is not newer than the installed one. Install it anyway?", info.version),
            h_flex().gap_2().child(request("fw-continue", "Install anyway", DaemonRequest::ContinueFirmwareUpdate(serial.clone()), cx)).child(dismiss),
        ),
        UpdateState::Complete => ("Firmware update complete.".to_string(), h_flex().child(dismiss)),
        UpdateState::Failed => (format!("Firmware update failed: {}", update.error.as_deref().unwrap_or("-")), h_flex().child(dismiss)),
        state => {
            let step = UPDATE_STEPS.iter().position(|s| *s == format!("{state:?}")).map_or(1, |i| i + 1);
            (
                format!("Updating firmware, step {step} of 8 ({}%). Keep the GoXLR connected and OpenMouse running.", update.progress),
                h_flex().child(
                    div().w(px(240.)).h(px(6.)).rounded_full().bg(Hsla { a: 0.12, ..cx.theme().foreground }).child(
                        div().h_full().rounded_full().bg(cx.theme().primary).w(px(240.0 * update.progress as f32 / 100.0)),
                    ),
                ),
            )
        }
    };
    let _ = p;
    div().flex().flex_col().gap_2().child(div().text_sm().child(text)).child(actions)
}

/// The utility's profile list: every profile has a menu (load, load colours,
/// delete, open the folder), and below the list Save and New.
pub(super) fn profile_manager(p: &mut GoxlrPanel, ctx: &Ctx, mic: bool, _window: &mut Window, cx: &mut Context<GoxlrPanel>) -> Div {
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
    let (current, mut names) = if mic {
        (ctx.mixer.mic_profile_name.clone(), ctx.status.files.mic_profiles.clone())
    } else {
        (ctx.mixer.profile_name.clone(), ctx.status.files.profiles.clone())
    };
    names.sort_by_key(|n| n.to_lowercase());
    let key: &'static str = if mic { "mic-profile" } else { "profile" };
    let panel = cx.entity().downgrade();
    // A wider right edge, so the scrollbar sits beside the rows, not on them.
    let mut rows = div().flex().flex_col().gap_1p5().p_2().pr(px(14.));
    for (index, name) in names.iter().enumerate() {
        let loaded = *name == current;
        let (panel, name) = (panel.clone(), name.clone());
        let label = if loaded { format!("{name}  (loaded)") } else { name.clone() };
        let menu = Button::new(SharedString::from(format!("{key}-menu-{index}")))
            .icon(IconName::Ellipsis)
            .ghost()
            .xsmall()
            .dropdown_menu(move |menu, _, _| {
                let send = |acts: Box<dyn Fn() -> Vec<Act>>| {
                    let panel = panel.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        let _ = panel.update(cx, |this, cx| this.send(acts(), cx));
                    }
                };
                let load = if mic { GoXLRCommand::LoadMicProfile(name.clone(), true) } else { GoXLRCommand::LoadProfile(name.clone(), true) };
                let mut menu = menu.item(PopupMenuItem::new("Load profile").disabled(loaded).on_click(send(Box::new(move || acts![load.clone()]))));
                if !mic {
                    menu = menu.item(PopupMenuItem::new("Load colors").on_click(send(Box::new({
                        let name = name.clone();
                        move || acts![GoXLRCommand::LoadProfileColours(name.clone())]
                    }))));
                }
                let delete = if mic { GoXLRCommand::DeleteMicProfile(name.clone()) } else { GoXLRCommand::DeleteProfile(name.clone()) };
                let (delete_panel, delete_name) = (panel.clone(), name.clone());
                let folder_panel = panel.clone();
                menu.item(PopupMenuItem::new("Delete").disabled(loaded).on_click(move |_, _, cx| {
                    let title = format!("Delete {delete_name}?");
                    let acts = acts![delete.clone()];
                    let _ = delete_panel.update(cx, |this, cx| this.confirm(title, "This cannot be undone.", "Delete", acts, cx));
                }))
                .separator()
                .item(PopupMenuItem::new("Open folder").on_click(move |_, _, cx| {
                    let path = if mic { PathTypes::MicProfiles } else { PathTypes::Profiles };
                    let _ = folder_panel.update(cx, |this, cx| this.request(vec![DaemonRequest::Daemon(DaemonCommand::OpenPath(path))], cx));
                }))
            });
        rows = rows.child(
            list_item(SharedString::from(format!("{key}-row-{index}")), String::new(), loaded, false, cx)
                .gap_2()
                .child(div().flex_1().child(label))
                .child(menu),
        );
    }
    let list = div()
        // A fixed height: the scroll area cannot scroll inside only a max height.
        // The main list fills its card; the mic tab's shows up to six.
        .h(px(if mic { names.len().clamp(1, 6) as f32 * 38.0 + 10.0 } else { p.row_h - FILES_CHROME }))
        .w_full()
        .min_w(px(200.))
        .overflow_y_scrollbar()
        .child(rows);

    let buttons = h_flex()
        .gap_2()
        .child(save_button(p, &format!("{key}-save"), move || {
            if mic { acts![GoXLRCommand::SaveMicProfile()] } else { acts![GoXLRCommand::SaveProfile()] }
        }, cx))
        .child(gx_button(SharedString::from(format!("{key}-new")), "New", false, cx).flex_1().on_click(cx.listener(
            move |this, _, _, cx| {
                this.sheet = Some(Sheet::NewProfile { mic });
                cx.notify();
            },
        )));
    // Wheel over the list scrolls only the list, not the page behind it.
    let list = div().w_full().on_scroll_wheel(|_, _, cx| cx.stop_propagation()).child(list);
    div().flex().flex_col().gap_2().child(list).child(buttons)
}

/// The sample library: pick a file, listen, add more, and optionally add the
/// pick to the sampler button that is open.
fn sample_library(p: &mut GoxlrPanel, ctx: &Ctx, add_to: Option<(SampleBank, SampleButtons)>, cx: &mut Context<GoxlrPanel>) -> Div {
    let library: Vec<String> = ctx.status.files.samples.keys().cloned().collect();
    let picked = p.pick("sample-lib").and_then(|s| library.iter().position(|n| n == s));
    let names = library.clone();
    let list = div().max_h(px(240.)).min_w(px(280.)).overflow_y_scrollbar().child(p.list(
        "sample-lib",
        library.iter().enumerate().map(|(i, n)| (i, n.clone(), false)).collect(),
        picked,
        move |this, i, cx| {
            if let Some(name) = names.get(i) {
                this.set_pick("sample-lib", name.clone(), cx)
            }
        },
        cx,
    ));
    let chosen = picked.and_then(|i| library.get(i).cloned());
    let listen = chosen.clone();
    let mut actions = h_flex()
        .gap_2()
        .child(gx_button("sample-upload", "Upload", false, cx).on_click(cx.listener(|this, _, _, cx| {
            this.upload(openmouse_goxlr::files::Kind::Samples, cx)
        })))
        .child(gx_button("sample-lib-listen", "Listen", listen.is_none(), cx).on_click(cx.listener(move |this, _, _, cx| {
            let Some(name) = &listen else { return };
            match openmouse_goxlr::files::sample_path(name) {
                Some(path) => cx.open_with_system(&path),
                None => this.show_error("That sample is no longer in the library.".into(), cx),
            }
        })))
        .child(open_folder("open-samples", "Folder", PathTypes::Samples, cx));
    if let Some((bank, button)) = add_to {
        let add = chosen.clone();
        actions = actions.child(gx_button("sample-lib-add", "Add to button", chosen.is_none(), cx).on_click(cx.listener(
            move |this, _, _, cx| {
                let Some(name) = add.clone() else { return };
                this.sheet = None;
                this.send(acts![GoXLRCommand::AddSample(bank, button, name)], cx)
            },
        )));
    }
    div().flex().flex_col().gap_2().child(list).child(actions)
}

/// Effect presets saved on disk; loading one replaces the active preset.
fn preset_library(p: &mut GoxlrPanel, ctx: &Ctx, close: bool, cx: &mut Context<GoxlrPanel>) -> Div {
    let mut presets = ctx.status.files.presets.clone();
    presets.sort_by_key(|n| n.to_lowercase());
    let picked = p.pick("preset-lib").and_then(|s| presets.iter().position(|n| n == s));
    let names = presets.clone();
    let list = div().max_h(px(240.)).min_w(px(240.)).overflow_y_scrollbar().child(p.list(
        "preset-lib",
        presets.iter().enumerate().map(|(i, n)| (i, n.clone(), false)).collect(),
        picked,
        move |this, i, cx| {
            if let Some(name) = names.get(i) {
                this.set_pick("preset-lib", name.clone(), cx)
            }
        },
        cx,
    ));
    let chosen = picked.and_then(|i| presets.get(i).cloned());
    let load = chosen.clone();
    div().flex().flex_col().gap_2().child(list).child(
        h_flex()
            .gap_2()
            .child(gx_button("preset-lib-load", "Load", chosen.is_none(), cx).on_click(cx.listener(move |this, _, _, cx| {
                let Some(name) = load.clone() else { return };
                if close {
                    this.sheet = None;
                }
                this.send(acts![GoXLRCommand::LoadEffectPreset(name)], cx)
            })))
            .child(open_folder("open-presets", "Folder", PathTypes::Presets, cx)),
    )
}

/// The utility's file tabs above the device tabs: profiles, samples, presets.
pub(super) fn files_panel(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> Div {
    let mut tabs = vec![(FilesTab::Profiles, "Profiles")];
    if !ctx.mini {
        tabs.push((FilesTab::Samples, "Sample library"));
        tabs.push((FilesTab::Presets, "Presets"));
    }
    if !tabs.iter().any(|(t, _)| *t == p.files) {
        p.files = FilesTab::Profiles;
    }
    let strip = folder_tabs("files-tab", &tabs, p.files, true, |this, tab, cx| {
        this.files = tab;
        cx.notify();
    }, cx);
    let body = match p.files {
        FilesTab::Profiles => profile_manager(p, ctx, false, window, cx),
        FilesTab::Samples => sample_library(p, ctx, None, cx),
        FilesTab::Presets => preset_library(p, ctx, false, cx),
    };
    div().flex().flex_col_reverse().w_full().child(folder_panel(cx).rounded_tl_none().p(px(6.)).child(body)).child(strip)
}

pub(super) fn render_system(p: &mut GoxlrPanel, ctx: &Ctx, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    let several = ctx.status.mixers.len() > 1;
    let open = |id: &'static str, icon: IconName, label: &'static str, sheet: Sheet, cx: &mut Context<GoxlrPanel>| {
        big_button(id, icon, label, cx).on_click(cx.listener(move |this, _, _, cx| {
            this.sheet = Some(sheet);
            cx.notify();
        }))
    };
    let mut buttons = h_flex().flex_wrap().justify_center().gap(px(15.)).child(open("sys-mic", IconName::MicVocal, "Microphone setup", Sheet::MicSetup, cx));
    if several {
        buttons = buttons.child(open("sys-device", IconName::ArrowLeftRight, "Device", Sheet::Device, cx));
    }
    buttons = buttons
        .child(open("sys-firmware", IconName::Cpu, "Firmware", Sheet::Firmware, cx))
        .child(open("sys-settings", IconName::Headphones, "Settings", Sheet::Settings, cx))
        .child(big_button("sys-logs", IconName::FolderOpen, "Logs", cx).on_click(cx.listener(|this, _, _, cx| {
            this.request(vec![DaemonRequest::Daemon(DaemonCommand::OpenPath(PathTypes::Logs))], cx)
        })));
    super::mixer::centred(row().child(p.group("System", None, None, cx).child(buttons)))
}

fn fact(label: &str, value: String, cx: &App) -> Div {
    h_flex()
        .gap_3()
        .child(div().w(px(180.)).text_sm().text_color(cx.theme().muted_foreground).child(label.to_string()))
        .child(div().text_sm().text_color(cx.theme().foreground).child(value))
}

pub(super) fn render_sheet(p: &mut GoxlrPanel, sheet: Sheet, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> Div {
    // The card stays inside the window; a long sheet scrolls in its body.
    let tallest = window.viewport_size().height - px(80.);
    let title = match sheet {
        Sheet::MicSetup => "Microphone setup",
        Sheet::PresetRename => "Rename preset",
        Sheet::PresetLibrary => "Preset library",
        Sheet::AddSample => "Sample library",
        Sheet::NewProfile { mic: true } => "New microphone profile",
        Sheet::NewProfile { mic: false } => "New profile",
        Sheet::Device => "Device",
        Sheet::Firmware => "Firmware",
        Sheet::Settings => "Settings",
    };
    let body: AnyElement = match sheet {
        Sheet::MicSetup => super::mic::render_mic_setup(p, ctx, window, cx).into_any_element(),
        Sheet::PresetRename => {
            let effects = ctx.mixer.effects.as_ref();
            let current = effects.map(|e| super::effects::preset_name(e, e.active_preset)).unwrap_or_default();
            p.text_action("preset-rename", "Preset name", &current, "Rename", false,
                |name| acts![GoXLRCommand::RenameActivePreset(name)], window, cx)
        }
        Sheet::PresetLibrary => preset_library(p, ctx, true, cx).into_any_element(),
        Sheet::AddSample => {
            let bank = ctx.mixer.sampler.as_ref().map_or(SampleBank::A, |s| s.active_bank);
            sample_library(p, ctx, Some((bank, p.sampler_button)), cx).into_any_element()
        }
        Sheet::NewProfile { mic } => div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child("New, from the defaults"))
            .child(p.text_action(&format!("new-{mic}"), "Name", "", "Create", false, move |name| {
                if mic { acts![GoXLRCommand::NewMicProfile(name)] } else { acts![GoXLRCommand::NewProfile(name)] }
            }, window, cx))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Save the loaded one under a new name"))
            .child(p.text_action(&format!("save-as-{mic}"), "Name", "", "Save as", false, move |name| {
                if mic { acts![GoXLRCommand::SaveMicProfileAs(name)] } else { acts![GoXLRCommand::SaveProfileAs(name)] }
            }, window, cx))
            .into_any_element(),
        Sheet::Device => {
            let mut serials: Vec<String> = ctx.status.mixers.keys().cloned().collect();
            serials.sort();
            let names = serials.clone();
            let current = serials.iter().position(|s| *s == ctx.serial);
            p.list("device", serials.iter().enumerate().map(|(i, s)| (i, s.clone(), false)).collect(), current, move |this, i, cx| {
                if let Some(serial) = names.get(i) {
                    this.sheet = None;
                    this.pick_serial(serial.clone(), cx)
                }
            }, cx)
            .into_any_element()
        }
        Sheet::Firmware => {
            let hardware = &ctx.mixer.hardware;
            let latest = ctx.status.config.latest_firmware.as_ref().and_then(|m| m[hardware.device_type].as_ref()).map(|d| d.version.clone());
            let outdated = latest.as_ref().is_some_and(|l| hardware.versions.firmware < *l) && !ctx.status.firmware.contains_key(&ctx.serial);
            let serial = ctx.serial.clone();
            let shown = version(latest.as_ref());
            let mut body = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(firmware_progress(p, &ctx.serial, ctx.status, cx))
                .child(fact("Model", if ctx.mini { "GoXLR Mini".into() } else { "GoXLR".into() }, cx))
                .child(fact("Serial number", hardware.serial_number.clone(), cx))
                .child(fact("Firmware", version(Some(&hardware.versions.firmware)), cx))
                .child(fact("Latest firmware", shown.clone(), cx))
                .child(fact("Audio firmware (DICE)", version(Some(&hardware.versions.dice)), cx))
                .child(fact("Manufactured", if hardware.manufactured_date.is_empty() { "-".into() } else { hardware.manufactured_date.clone() }, cx))
                .child(fact("Driver version", version(ctx.status.config.driver_interface.version.as_ref()), cx));
            if outdated {
                body = body.child(h_flex().pt_2().child(gx_button("fw-update", "Update firmware", false, cx).on_click(cx.listener(move |this, _, _, cx| {
                    let title = format!("Update the firmware to {shown}?");
                    let request = DaemonRequest::RunFirmwareUpdate(serial.clone(), None, false);
                    this.confirm(title, "Keep the GoXLR connected and OpenMouse running until it finishes.", "Update", vec![Act::Req(request)], cx)
                }))));
            }
            body.into_any_element()
        }
        Sheet::Settings => {
            let mixer = ctx.mixer;
            let settings = &mixer.settings;
            // Full width rows in a fixed width card.
            let mut body = div().flex().flex_col().gap_3().w(px(380.));
            if ctx.mini || supports_mix2(mixer) {
                body = body.child(p.radio("vod-mode", "Stream mix 2 behaviour",
                    vec![(VodMode::Routable, "Routable".to_string(), false), (VodMode::StreamNoMusic, "Stream mix without music".to_string(), false)],
                    Some(settings.vod_mode), |this, m, cx| this.send(acts![GoXLRCommand::SetVodMode(m)], cx), cx).w_full());
            }
            body = body.child(widget("Mute hold duration", cx).w_full().child(div().px_3().py_2().child(p.hslider("hold-duration", settings.mute_hold_duration as f32, (0.0, 5000.0, 50.0), &ms, false,
                |v| acts![GoXLRCommand::SetMuteHoldDuration(v as u16)], window, cx))));
            if !ctx.mini {
                if let Some(sampler) = &mixer.sampler {
                    let seconds = (sampler.record_buffer as f32 / 1000.0).ceil();
                    body = body.child(widget("Sampler pre-record buffer", cx).w_full().child(div().px_3().py_2().child(p.hslider("pre-buffer", seconds, (0.0, 30.0, 1.0), &|v| format!("{} s", v.round()), false,
                        |v| acts![GoXLRCommand::SetSamplerPreBufferDuration((v * 1000.0) as u16)], window, cx))));
                }
                body = body.child(widget("Sampler fade duration", cx).w_full().child(div().px_3().py_2().child(p.hslider("fade-duration", settings.fade_duration as f32, (0.0, 20000.0, 100.0), &ms, false,
                    |v| acts![GoXLRCommand::SetSamplerFadeDuration(v as u32)], window, cx))));
            }
            body = body.child(p.check("vc-mute", "Muting chat also mutes the mic to chat", settings.vc_mute_also_mute_cm,
                |this, on, cx| this.send(acts![GoXLRCommand::SetVCMuteAlsoMuteCM(on)], cx), cx));
            if !ctx.mini {
                body = body
                    .child(p.check("monitor-fx", "Hear effects in the mic monitor", settings.enable_monitor_with_fx,
                        |this, on, cx| this.send(acts![GoXLRCommand::SetMonitorWithFx(on)], cx), cx))
                    .child(p.check("reset-sampler", "Reset sampler function on clear", settings.reset_sampler_on_clear,
                        |this, on, cx| this.send(acts![GoXLRCommand::SetSamplerResetOnClear(on)], cx), cx))
                    .child(p.check("lock-faders", "Lock faders", settings.lock_faders,
                        |this, on, cx| this.send(acts![GoXLRCommand::SetLockFaders(on)], cx), cx));
            }
            body.into_any_element()
        }
    };
    div()
        .flex()
        .flex_col()
        .min_w(px(360.))
        .max_w(px(820.))
        .max_h(tallest)
        .mx_4()
        .rounded_lg()
        .overflow_hidden()
        .border_1()
        .border_color(cx.theme().primary)
        .bg(cx.theme().background)
        .shadow_lg()
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .pl_5()
                .pr_2()
                .py_2()
                .bg(surface(cx, 3))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(
                    div()
                        .id("sheet-close")
                        .size(px(28.))
                        .rounded_md()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|b| b.bg(surface(cx, 4)))
                        .child(Icon::new(IconName::X).size(px(16.)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sheet = None;
                            cx.notify();
                        })),
                ),
        )
        .child(div().id("sheet-body").flex_1().min_h_0().overflow_y_scroll().p_5().child(body))
}

/// A Save button that shows "Saved" with a check in the theme colour, fading back,
/// once the save went through.
fn save_button(p: &GoxlrPanel, key: &str, acts: impl Fn() -> Vec<Act> + 'static, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    let owned = key.to_string();
    let saved = p.saved.as_ref().filter(|(saved, _)| saved == key).map(|(_, seq)| *seq);
    let button = gx_button(SharedString::from(key.to_string()), if saved.is_some() { "Saved" } else { "Save" }, false, cx)
        .flex_1()
        .on_click(cx.listener(move |this, _, _, cx| this.save(owned.clone(), acts(), cx)));
    let Some(seq) = saved else { return button.into_any_element() };
    let tone = cx.theme().primary;
    button
        // The check before the word.
        .flex_row_reverse()
        .text_color(tone)
        .child(Icon::new(IconName::Check).size(px(14.)).text_color(tone))
        .with_animation(
            ElementId::NamedInteger("saved".into(), seq),
            Animation::new(SAVED_SHOWN),
            move |b, t| {
                // A quick flash that settles, then fades back to the plain button.
                let glow = if t < 0.15 { t / 0.15 } else { 1.0 - (t - 0.15) / 0.85 };
                b.bg(tone.opacity(0.12 + 0.28 * glow)).border_1().border_color(tone.opacity(0.3 + 0.7 * glow))
            },
        )
        .into_any_element()
}
