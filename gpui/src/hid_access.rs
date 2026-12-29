//! Linux hidraw permissions: whether OpenMouse Desktop can reach the mice
//! and keyboards plugged in, and installing the udev rules that let it.
//!
//! `/dev/hidraw*` nodes are root-only unless a udev rule opens them up.
//! OpenMouse Desktop checks for blocked USB mice/receivers/keyboards on
//! Linux and offers to install the rules through `pkexec` (the desktop's
//! own password prompt), matching OpenMouse Bridge's approach.
//!
//! The rules are not vendor lists: they open every hidraw node of a USB
//! device that has a mouse or keyboard interface (a mouse, a receiver it
//! pairs with, or a keyboard). That includes the device's vendor-defined
//! interface, which is where settings are read and written, so a new brand
//! works without a rule change.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// Where the rule goes.
pub const RULE_PATH: &str = "/etc/udev/rules.d/69-openmouse-desktop.rules";

/// Where the mouse rule's helper goes. Next to the rules directory rather
/// than under `/usr`, which is read-only on image-based distros.
pub const HELPER_PATH: &str = "/etc/udev/openmouse-desktop-is-mouse";

/// Where the keyboard rule's helper goes.
pub const KEYBOARD_HELPER_PATH: &str = "/etc/udev/openmouse-desktop-is-keyboard";

/// The udev rule, with `@ACCESS@` where [`rule`] puts the access it grants.
pub const RULE_TEMPLATE: &str = r#"# OpenMouse Desktop: let the signed-in user reach mice and keyboards over hidraw.
# Installed by OpenMouse Desktop; safe to delete on uninstall.
# Every hidraw node of a USB device with a mouse interface (a mouse or its
# receiver), including the vendor interface its settings go through.
SUBSYSTEM=="hidraw", SUBSYSTEMS=="usb", PROGRAM="/bin/sh /etc/udev/openmouse-desktop-is-mouse %S%p", @ACCESS@
# Every hidraw node of a USB device with a keyboard interface, including the
# vendor interface VIA/QMK remapping and lighting go through.
SUBSYSTEM=="hidraw", SUBSYSTEMS=="usb", PROGRAM="/bin/sh /etc/udev/openmouse-desktop-is-keyboard %S%p", @ACCESS@
# Macros: the virtual keyboard they press keys on, and the keyboard side of a
# Logitech mouse, whose spare keys start and stop Toggle macros.
KERNEL=="uinput", SUBSYSTEM=="misc", OPTIONS+="static_node=uinput", @ACCESS@
SUBSYSTEM=="input", KERNEL=="event*", ATTRS{idVendor}=="046d", PROGRAM="/bin/sh /etc/udev/openmouse-desktop-is-mouse %S%p", @ACCESS@
SUBSYSTEM=="usb", ATTR{idVendor}=="1220", ATTR{idProduct}=="8fe0", @ACCESS@
SUBSYSTEM=="usb", ATTR{idVendor}=="1220", ATTR{idProduct}=="8fe4", @ACCESS@
"#;

/// Access for the user at the seat only, through an ACL logind (or elogind)
/// sets on nodes tagged `uaccess`. Other accounts get none, which matters
/// because a combo receiver also exposes its keyboard interface here.
const SEAT_ACCESS: &str = r#"TAG+="uaccess""#;

/// Without logind nothing turns `uaccess` into an ACL (OpenRC without
/// elogind, for one), so the nodes go to the account that installed the rule
/// (by uid, which udev and eudev both take for `OWNER`). Never `MODE="0666"`:
/// that would hand a combo receiver's keyboard to every local account.
fn owner_access(uid: u32) -> String {
    format!(r#"OWNER="{uid}", MODE="0600""#)
}

/// The rule for this system: seat-only access where logind runs, which
/// `/run/systemd/seats` shows while it does, and otherwise access for this
/// account only.
pub fn rule() -> String {
    rule_for(
        std::path::Path::new("/run/systemd/seats").is_dir(),
        current_uid(),
    )
}

#[cfg(target_os = "linux")]
fn current_uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

#[cfg(not(target_os = "linux"))]
fn current_uid() -> u32 {
    0
}

fn rule_for(seat_acl: bool, uid: u32) -> String {
    let access = if seat_acl {
        SEAT_ACCESS.to_owned()
    } else {
        owner_access(uid)
    };
    RULE_TEMPLATE.replace("@ACCESS@", &access)
}

/// The rule's helper: exits 0 when the hidraw node at sysfs path `$1` belongs
/// to a USB device with a mouse interface. [`usb_device`] and
/// [`has_mouse_interface`] are the same check in Rust.
pub const HELPER: &str = r##"#!/bin/sh
# OpenMouse Desktop udev helper for /etc/udev/rules.d/69-openmouse-desktop.rules;
# safe to delete with it. Succeeds when the hidraw device at sysfs path $1
# belongs to a USB device with a mouse interface: a boot-protocol mouse, or a
# HID interface whose report descriptor has a Generic Desktop Mouse collection.
dev=$(readlink -f "$1/device") || exit 1
while [ ! -f "$dev/bNumInterfaces" ]; do
    [ "$dev" != / ] || exit 1
    dev=$(dirname "$dev")
done
interfaces="$dev/${dev##*/}:"
want=$(($(cat "$dev/bNumInterfaces")))

# Whether report descriptor $1 has a Generic Desktop Mouse application
# collection. Parses HID items, so a Report ID between the Usage Page and the
# Usage, or a 2-byte Usage Page, still counts. Short usages take the Usage
# Page in force at the main item; 4-byte usages carry their own.
is_mouse_descriptor() {
    set -- $(od -An -tu1 -v "$1")
    page=0
    usages=""
    while [ "$#" -gt 0 ]; do
        prefix=$1
        shift
        if [ "$prefix" -eq 254 ]; then
            [ "$#" -ge 2 ] || return 1
            skip=$(($1 + 2))
            [ "$#" -ge "$skip" ] || return 1
            shift "$skip"
            continue
        fi
        size=$((prefix & 3))
        [ "$size" -eq 3 ] && size=4
        [ "$#" -ge "$size" ] || return 1
        value=0
        byte=0
        while [ "$byte" -lt "$size" ]; do
            value=$((value | ($1 << (8 * byte))))
            shift
            byte=$((byte + 1))
        done
        kind=$(((prefix >> 2) & 3))
        case "$kind:$((prefix >> 4))" in
            1:0) page=$value ;;
            2:0)
                if [ "$size" -eq 4 ]; then usages="$usages $value"; else usages="$usages s$value"; fi
                ;;
            0:10)
                if [ "$value" -eq 1 ]; then
                    for usage in $usages; do
                        case "$usage" in s*) usage=$(((page << 16) | ${usage#s})) ;; esac
                        [ "$usage" -eq 65538 ] && return 0
                    done
                fi
                ;;
        esac
        [ "$kind" -eq 0 ] && usages=""
    done
    return 1
}

# On hotplug the interfaces, and the report descriptors under them, appear
# one by one: wait (up to a second) until every interface and every HID
# interface's descriptor is there.
complete() {
    count=0
    for interface in "$interfaces"*; do
        [ -e "$interface" ] || return 1
        count=$((count + 1))
        [ "$(cat "$interface/bInterfaceClass" 2>/dev/null)" = 03 ] || continue
        for descriptor in "$interface"/*/report_descriptor; do
            [ -e "$descriptor" ] || return 1
        done
    done
    [ "$count" -ge "$want" ]
}
tries=0
until complete || [ "$tries" -ge 10 ]; do
    tries=$((tries + 1))
    sleep 0.1
done

for interface in "$interfaces"*; do
    [ "$(cat "$interface/bInterfaceClass" 2>/dev/null)" = 03 ] || continue
    [ "$(cat "$interface/bInterfaceProtocol" 2>/dev/null)" = 02 ] && exit 0
    for descriptor in "$interface"/*/report_descriptor; do
        [ -r "$descriptor" ] && is_mouse_descriptor "$descriptor" && exit 0
    done
done
exit 1
"##;

/// The keyboard rule's helper: exits 0 when the hidraw node at sysfs path
/// `$1` belongs to a USB device with a keyboard interface. [`usb_device`]
/// and [`has_keyboard_interface`] are the same check in Rust.
pub const HELPER_KEYBOARD: &str = r##"#!/bin/sh
# OpenMouse Desktop udev helper for /etc/udev/rules.d/69-openmouse-desktop.rules;
# safe to delete with it. Succeeds when the hidraw device at sysfs path $1
# belongs to a USB device with a keyboard interface: a boot-protocol keyboard,
# or a HID interface whose report descriptor has a Generic Desktop Keyboard
# collection. VIA/QMK boards expose that collection, so they count too.
dev=$(readlink -f "$1/device") || exit 1
while [ ! -f "$dev/bNumInterfaces" ]; do
    [ "$dev" != / ] || exit 1
    dev=$(dirname "$dev")
done
interfaces="$dev/${dev##*/}:"
want=$(($(cat "$dev/bNumInterfaces")))

# Whether report descriptor $1 has a Generic Desktop Keyboard application
# collection. Parses HID items, so a Report ID between the Usage Page and the
# Usage, or a 2-byte Usage Page, still counts. Short usages take the Usage
# Page in force at the main item; 4-byte usages carry their own. A Global
# Push/Pop saves and restores that page, so a descriptor that switches to a
# vendor page and pops back still finds the Keyboard collection.
is_keyboard_descriptor() {
    set -- $(od -An -tu1 -v "$1")
    page=0
    usages=""
    stack=""
    while [ "$#" -gt 0 ]; do
        prefix=$1
        shift
        if [ "$prefix" -eq 254 ]; then
            [ "$#" -ge 2 ] || return 1
            skip=$(($1 + 2))
            [ "$#" -ge "$skip" ] || return 1
            shift "$skip"
            continue
        fi
        size=$((prefix & 3))
        [ "$size" -eq 3 ] && size=4
        [ "$#" -ge "$size" ] || return 1
        value=0
        byte=0
        while [ "$byte" -lt "$size" ]; do
            value=$((value | ($1 << (8 * byte))))
            shift
            byte=$((byte + 1))
        done
        kind=$(((prefix >> 2) & 3))
        case "$kind:$((prefix >> 4))" in
            1:0) page=$value ;;
            1:10) stack="$stack $page" ;;
            1:11)
                if [ "$stack" ]; then
                    page=${stack##* }
                    stack=${stack% *}
                fi
                ;;
            2:0)
                if [ "$size" -eq 4 ]; then usages="$usages $value"; else usages="$usages s$value"; fi
                ;;
            0:10)
                if [ "$value" -eq 1 ]; then
                    for usage in $usages; do
                        case "$usage" in s*) usage=$(((page << 16) | ${usage#s})) ;; esac
                        [ "$usage" -eq 65542 ] && return 0
                    done
                fi
                ;;
        esac
        [ "$kind" -eq 0 ] && usages=""
    done
    return 1
}

# On hotplug the interfaces, and the report descriptors under them, appear
# one by one: wait (up to a second) until every interface and every HID
# interface's descriptor is there.
complete() {
    count=0
    for interface in "$interfaces"*; do
        [ -e "$interface" ] || return 1
        count=$((count + 1))
        [ "$(cat "$interface/bInterfaceClass" 2>/dev/null)" = 03 ] || continue
        for descriptor in "$interface"/*/report_descriptor; do
            [ -e "$descriptor" ] || return 1
        done
    done
    [ "$count" -ge "$want" ]
}
tries=0
until complete || [ "$tries" -ge 10 ]; do
    tries=$((tries + 1))
    sleep 0.1
done

for interface in "$interfaces"*; do
    [ "$(cat "$interface/bInterfaceClass" 2>/dev/null)" = 03 ] || continue
    [ "$(cat "$interface/bInterfaceProtocol" 2>/dev/null)" = 01 ] && exit 0
    for descriptor in "$interface"/*/report_descriptor; do
        [ -r "$descriptor" ] && is_keyboard_descriptor "$descriptor" && exit 0
    done
done
exit 1
"##;

/// The root shell script that installs [`HELPER`], [`HELPER_KEYBOARD`] and
/// the [`rule`] (`$3`) and applies them to devices already plugged in, so no
/// replug or reboot is needed. Each file is written in full beside its place
/// and then moved over it, so a failed install never leaves half a helper
/// behind. The helpers go first so the rule never runs without them.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const INSTALL_SCRIPT: &str = r#"set -eu
umask 022
place() {
    tmp=$(mktemp "$(dirname "$2")/.openmouse-desktop.XXXXXX")
    if printf '%s' "$1" > "$tmp" && chmod 0644 "$tmp" && mv -f "$tmp" "$2"; then
        return 0
    fi
    rm -f "$tmp"
    return 1
}
place "$1" /etc/udev/openmouse-desktop-is-mouse
place "$2" /etc/udev/openmouse-desktop-is-keyboard
place "$3" /etc/udev/rules.d/69-openmouse-desktop.rules
udevadm control --reload-rules
udevadm trigger --subsystem-match=hidraw --subsystem-match=input --subsystem-match=misc --subsystem-match=usb --action=change
udevadm settle --timeout=5 || true
"#;

const HELPER_FILE: &str = "openmouse-desktop-is-mouse";
const KEYBOARD_HELPER_FILE: &str = "openmouse-desktop-is-keyboard";
const RULE_FILE: &str = "69-openmouse-desktop.rules";

/// The terminal command that installs the copies [`save_rule_files`] wrote to
/// `dir`, for when `pkexec` is missing or fails.
pub fn manual_command(dir: &Path) -> String {
    format!(
        "sudo install -m 0644 {mouse} {HELPER_PATH} && sudo install -m 0644 {keyboard} {KEYBOARD_HELPER_PATH} && sudo install -m 0644 {rule} {RULE_PATH} && sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=input --subsystem-match=misc --subsystem-match=usb --action=change",
        mouse = shell_quote(&dir.join(HELPER_FILE)),
        keyboard = shell_quote(&dir.join(KEYBOARD_HELPER_FILE)),
        rule = shell_quote(&dir.join(RULE_FILE)),
    )
}

/// `path` as one shell word, whatever it contains.
fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// Saves the rule and its helpers under the user's cache directory for
/// [`manual_command`]; returns that directory.
pub fn save_rule_files() -> anyhow::Result<PathBuf> {
    use anyhow::Context as _;
    let cache = dirs::cache_dir().context("could not find the cache directory")?;
    let dir = cache.join("openmouse");
    fs::create_dir_all(&dir).with_context(|| format!("could not create {}", dir.display()))?;
    for (name, text) in [
        (HELPER_FILE, HELPER.to_owned()),
        (KEYBOARD_HELPER_FILE, HELPER_KEYBOARD.to_owned()),
        (RULE_FILE, rule()),
    ] {
        let path = dir.join(name);
        fs::write(&path, text).with_context(|| format!("could not write {}", path.display()))?;
    }
    Ok(dir)
}

/// The USB device a hidraw node (`/sys/class/hidraw/hidrawN`) belongs to:
/// the nearest ancestor of its HID device with `bNumInterfaces`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn usb_device(hidraw: &Path) -> Option<PathBuf> {
    let device = fs::canonicalize(hidraw.join("device")).ok()?;
    device
        .ancestors()
        .find(|dir| dir.join("bNumInterfaces").is_file())
        .map(Path::to_path_buf)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn goxlr_nodes(usb_devices: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(usb_devices) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            let read = |name: &str| fs::read_to_string(dir.join(name)).ok().map(|text| text.trim().to_string());
            let goxlr = read("idVendor")? == "1220" && matches!(read("idProduct")?.as_str(), "8fe0" | "8fe4");
            let bus: u16 = read("busnum")?.parse().ok()?;
            let device: u16 = read("devnum")?.parse().ok()?;
            goxlr.then(|| PathBuf::from(format!("/dev/bus/usb/{bus:03}/{device:03}")))
        })
        .collect()
}

/// Whether the USB device at `usb` (a sysfs directory) has a HID interface
/// that is a boot-protocol device of class `protocol`, or one whose
/// descriptors `describes` claims for it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn has_interface(usb: &Path, protocol: &str, describes: fn(&Path) -> bool) -> bool {
    let Some(prefix) = usb
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| format!("{name}:"))
    else {
        return false;
    };
    let Ok(entries) = fs::read_dir(usb) else {
        return false;
    };
    entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .map(|entry| entry.path())
        .any(|interface| {
            attribute(&interface, "bInterfaceClass").as_deref() == Some("03")
                && (attribute(&interface, "bInterfaceProtocol").as_deref() == Some(protocol)
                    || describes(&interface))
        })
}

/// Whether the USB device at `usb` (a sysfs directory) has a HID interface
/// that is a boot-protocol mouse or describes a Generic Desktop Mouse.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn has_mouse_interface(usb: &Path) -> bool {
    has_interface(usb, "02", describes_mouse)
}

/// Whether the USB device at `usb` (a sysfs directory) has a HID interface
/// that is a boot-protocol keyboard — which every VIA/QMK board exposes — or
/// describes a Generic Desktop Keyboard.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn has_keyboard_interface(usb: &Path) -> bool {
    has_interface(usb, "01", describes_keyboard)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn attribute(dir: &Path, name: &str) -> Option<String> {
    fs::read_to_string(dir.join(name))
        .ok()
        .map(|value| value.trim().to_owned())
}

/// Whether any HID device under `interface` has a mouse report descriptor.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn describes_mouse(interface: &Path) -> bool {
    fs::read_dir(interface).is_ok_and(|entries| {
        entries
            .flatten()
            .filter_map(|entry| fs::read(entry.path().join("report_descriptor")).ok())
            .any(|descriptor| has_mouse_collection(&descriptor))
    })
}

/// Whether any HID device under `interface` has a keyboard report descriptor.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn describes_keyboard(interface: &Path) -> bool {
    fs::read_dir(interface).is_ok_and(|entries| {
        entries
            .flatten()
            .filter_map(|entry| fs::read(entry.path().join("report_descriptor")).ok())
            .any(|descriptor| has_keyboard_collection(&descriptor))
    })
}

/// Whether a report descriptor has a Generic Desktop Mouse application
/// collection. Parses HID items the way the helper's `is_mouse_descriptor`
/// does: short usages take the Usage Page in force at the main item, 4-byte
/// usages carry their own, and long items are skipped.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn has_mouse_collection(descriptor: &[u8]) -> bool {
    mouse_report_ids(descriptor).is_some()
}

/// Whether a report descriptor has a Generic Desktop Keyboard application
/// collection. Parsed like [`has_mouse_collection`].
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn has_keyboard_collection(descriptor: &[u8]) -> bool {
    keyboard_report_ids(descriptor).is_some()
}

/// The Generic Desktop Mouse and Keyboard application collection usages the
/// rules' helpers and the checks above look for.
const MOUSE: u32 = 0x0001_0002;
const KEYBOARD: u32 = 0x0001_0006;

/// The report IDs the Generic Desktop Mouse application collections of a
/// report descriptor send, parsed like [`has_mouse_collection`]: empty when
/// the descriptor numbers no reports, `None` without a mouse collection.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn mouse_report_ids(descriptor: &[u8]) -> Option<Vec<u8>> {
    collection_report_ids(descriptor, MOUSE)
}

/// The report IDs the Generic Desktop Keyboard application collections of a
/// report descriptor send, parsed the same way.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn keyboard_report_ids(descriptor: &[u8]) -> Option<Vec<u8>> {
    collection_report_ids(descriptor, KEYBOARD)
}

/// The report IDs the application collections for `collection` send, parsed
/// like [`has_mouse_collection`]: empty when the descriptor numbers no
/// reports, `None` without such a collection.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn collection_report_ids(descriptor: &[u8], collection: u32) -> Option<Vec<u8>> {
    let mut page = 0_u32;
    let mut usages: Vec<(Option<u32>, u32)> = Vec::new();
    let mut report_id = None;
    let mut pushed = Vec::new();
    let mut depth = 0_usize;
    let mut collection_depth = None;
    let mut found = false;
    let mut ids = Vec::new();
    let mut at = 0;
    while let Some(&prefix) = descriptor.get(at) {
        at += 1;
        if prefix == 0xfe {
            let Some(&size) = descriptor.get(at) else {
                break;
            };
            at += 2 + usize::from(size);
            continue;
        }
        let size = match prefix & 3 {
            3 => 4,
            size => usize::from(size),
        };
        let Some(data) = descriptor.get(at..at + size) else {
            break;
        };
        at += size;
        let value = data.iter().enumerate().fold(0_u32, |value, (index, byte)| {
            value | (u32::from(*byte) << (8 * index))
        });
        let kind = (prefix >> 2) & 3;
        match (kind, prefix >> 4) {
            (1, 0) => page = value,
            (1, 8) => report_id = Some(value as u8),
            (1, 0xa) => pushed.push((page, report_id)),
            (1, 0xb) => (page, report_id) = pushed.pop().unwrap_or((page, report_id)),
            (2, 0) => usages.push(if size == 4 {
                (Some(value >> 16), value & 0xffff)
            } else {
                (None, value)
            }),
            (0, 0xa) => {
                let in_collection = value == 1
                    && usages
                        .iter()
                        .any(|(usage_page, usage)| (usage_page.unwrap_or(page) << 16 | usage) == collection);
                if in_collection && collection_depth.is_none() {
                    collection_depth = Some(depth);
                    found = true;
                }
                depth += 1;
            }
            (0, 0xc) => {
                depth = depth.saturating_sub(1);
                if collection_depth == Some(depth) {
                    collection_depth = None;
                }
            }
            (0, 8) if collection_depth.is_some() => ids.extend(report_id),
            _ => {}
        }
        if kind == 0 {
            usages.clear();
        }
    }
    ids.sort_unstable();
    ids.dedup();
    found.then_some(ids)
}

#[cfg(target_os = "linux")]
mod imp {
    use std::{
        collections::HashMap, ffi::CString, fs, os::unix::ffi::OsStrExt, path::Path,
        process::Command,
    };

    use anyhow::{Context, Result, bail};

    use super::{
        HELPER, HELPER_KEYBOARD, INSTALL_SCRIPT, goxlr_nodes, has_keyboard_interface,
        has_mouse_interface, rule, usb_device,
    };

    /// The `/dev/hidraw*` nodes of USB mice, keyboards and receivers, and the
    /// GoXLR's USB node while its plugin is on, that OpenMouse Desktop cannot
    /// open for reading and writing. Empty when all are reachable or none are
    /// plugged in.
    pub fn blocked_devices() -> Vec<String> {
        let entries = fs::read_dir("/sys/class/hidraw").into_iter().flatten();
        let mut devices = HashMap::new();
        let mut blocked: Vec<String> = entries
            .flatten()
            .filter(|entry| {
                usb_device(&entry.path()).is_some_and(|usb| {
                    *devices
                        .entry(usb)
                        .or_insert_with_key(|usb| {
                            has_mouse_interface(usb) || has_keyboard_interface(usb)
                        })
                })
            })
            .map(|entry| Path::new("/dev").join(entry.file_name()))
            .filter(|node| !accessible(node))
            .map(|node| node.display().to_string())
            .collect();
        if crate::macro_runner::plays_macros() && !accessible(Path::new("/dev/uinput")) {
            blocked.push("/dev/uinput".to_string());
        }
        if openmouse_goxlr::enabled() {
            blocked.extend(
                goxlr_nodes(Path::new("/sys/bus/usb/devices"))
                    .into_iter()
                    .filter(|node| !accessible(node))
                    .map(|node| node.display().to_string()),
            );
        }
        blocked.sort();
        blocked
    }

    /// Whether this process may open `node` read-write. Only a permission
    /// error counts as blocked: a node that vanished mid-scan is not.
    fn accessible(node: &Path) -> bool {
        let Ok(path) = CString::new(node.as_os_str().as_bytes()) else {
            return true;
        };
        // SAFETY: `path` is a valid NUL-terminated string for the call.
        if unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) } == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() != Some(libc::EACCES)
    }

    /// Installs the rules and helpers as root through `pkexec`, which shows
    /// the desktop's password prompt. Blocks until the user answers.
    pub fn install_rule() -> Result<()> {
        let output = Command::new("pkexec")
            .args(["/bin/sh", "-c", INSTALL_SCRIPT, "openmouse-desktop-udev"])
            .arg(HELPER)
            .arg(HELPER_KEYBOARD)
            .arg(rule())
            .output()
            .context("could not run pkexec; is polkit installed?")?;
        match output.status.code() {
            Some(0) => Ok(()),
            // pkexec: 126 when the user dismissed the prompt, 127 when not
            // authorized or no polkit agent is running.
            Some(126) => bail!("the password prompt was cancelled"),
            Some(127) => bail!("not authorized, or no polkit agent is running"),
            _ => bail!(
                "installing the udev rule failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        }
    }

    /// Whether an existing OpenMouse udev rule predates keyboard support.
    pub fn rule_needs_update() -> bool {
        super::rule_needs_update_at(
            Path::new(super::RULE_PATH),
            Path::new(super::KEYBOARD_HELPER_PATH),
        )
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use anyhow::{Result, bail};

    pub fn blocked_devices() -> Vec<String> {
        Vec::new()
    }

    pub fn install_rule() -> Result<()> {
        bail!("udev rules are Linux-only")
    }

    pub fn rule_needs_update() -> bool {
        false
    }
}

/// Whether an installed OpenMouse udev rule on disk predates keyboard access:
/// the rule file exists (from an earlier install), but either the keyboard
/// helper is missing or no active rule line references it yet.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn rule_needs_update_at(rule_path: &Path, keyboard_helper: &Path) -> bool {
    let Ok(installed) = fs::read_to_string(rule_path) else {
        return false;
    };
    let has_keyboard_rule = installed.lines().any(|line| {
        let trimmed = line.trim_start();
        !trimmed.starts_with('#')
            && trimmed.contains("PROGRAM=")
            && trimmed.contains(KEYBOARD_HELPER_PATH)
    });
    !keyboard_helper.is_file() || !has_keyboard_rule
}

pub use imp::{blocked_devices, install_rule, rule_needs_update};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goxlr_usb_nodes_come_from_the_sysfs_bus_and_device_numbers() {
        let root = std::env::temp_dir().join(format!("openmouse-goxlr-sysfs-{}", std::process::id()));
        let device = |name: &str, vendor: &str, product: &str, bus: &str, number: &str| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            for (file, text) in [("idVendor", vendor), ("idProduct", product), ("busnum", bus), ("devnum", number)] {
                fs::write(dir.join(file), format!("{text}\n")).unwrap();
            }
        };
        device("1-1", "1220", "8fe4", "1", "7");
        device("1-2", "046d", "c539", "1", "8");
        device("2-3", "1220", "8fe0", "2", "12");
        fs::create_dir_all(root.join("1-1.interface")).unwrap();
        let mut nodes = goxlr_nodes(&root);
        nodes.sort();
        let _ = fs::remove_dir_all(&root);
        assert_eq!(nodes, [PathBuf::from("/dev/bus/usb/001/007"), PathBuf::from("/dev/bus/usb/002/012")]);
    }

    /// The text between `<<'MARKER'` and `MARKER` in install-linux.sh.
    fn installer_heredoc(marker: &str) -> String {
        let script = include_str!("../../install-linux.sh").replace("\r\n", "\n");
        let open = format!("<<'{marker}'\n");
        let start = script.find(&open).expect("installer heredoc start") + open.len();
        let end = start
            + script[start..]
                .find(&format!("\n{marker}\n"))
                .expect("installer heredoc end");
        format!("{}\n", &script[start..end])
    }

    #[test]
    fn the_installer_writes_the_same_rule_and_helpers() {
        assert_eq!(installer_heredoc("OPENMOUSE_UDEV_RULE"), RULE_TEMPLATE);
        assert_eq!(installer_heredoc("OPENMOUSE_UDEV_HELPER"), HELPER);
        assert_eq!(installer_heredoc("OPENMOUSE_UDEV_HELPER_KEYBOARD"), HELPER_KEYBOARD);
    }

    fn hidraw_lines(rule: &str) -> Vec<&str> {
        let lines: Vec<&str> = rule
            .lines()
            .filter(|line| line.starts_with(r#"SUBSYSTEM=="hidraw""#))
            .collect();
        assert_eq!(lines.len(), 2, "{rule}");
        lines
    }

    #[test]
    fn the_rule_grants_the_seat_with_logind_and_the_owner_without() {
        let seat = rule_for(true, 1000);
        let lines = hidraw_lines(&seat);
        assert!(lines[0].contains(&format!("PROGRAM=\"/bin/sh {HELPER_PATH} %S%p\"")));
        assert!(lines[1].contains(&format!("PROGRAM=\"/bin/sh {KEYBOARD_HELPER_PATH} %S%p\"")));
        assert!(lines.iter().all(|line| line.contains(r#"TAG+="uaccess""#)), "{lines:?}");
        assert!(!seat.contains("0666"));
        assert!(!seat.contains("OWNER"));

        let open = rule_for(false, 1000);
        let lines = hidraw_lines(&open);
        assert!(lines.iter().all(|line| line.contains(r#"OWNER="1000", MODE="0600""#)), "{lines:?}");
        assert!(lines.iter().all(|line| !line.contains("uaccess")));
        assert!(!open.contains("0666"), "no node is opened to every account");

        assert!(INSTALL_SCRIPT.contains(HELPER_PATH));
        assert!(INSTALL_SCRIPT.contains(KEYBOARD_HELPER_PATH));
        assert!(INSTALL_SCRIPT.contains(RULE_PATH));
        assert!(manual_command(Path::new("/tmp")).contains(KEYBOARD_HELPER_PATH));
    }

    #[test]
    fn the_rule_opens_both_goxlr_models_and_applies_to_plugged_in_ones() {
        let seat = rule_for(true, 1000);
        for product in ["8fe0", "8fe4"] {
            let line = format!(r#"SUBSYSTEM=="usb", ATTR{{idVendor}}=="1220", ATTR{{idProduct}}=="{product}", TAG+="uaccess""#);
            assert!(seat.lines().any(|l| l == line), "{seat}");
        }
        assert!(INSTALL_SCRIPT.contains("--subsystem-match=usb"));
        assert!(manual_command(Path::new("/tmp")).contains("--subsystem-match=usb"));
    }

    #[test]
    fn mouse_collections_are_parsed_not_pattern_matched() {
        assert!(has_mouse_collection(&[
            0x05, 0x01, 0x85, 0x02, 0x09, 0x02, 0xa1, 0x01
        ]));
        assert!(has_mouse_collection(&[
            0x06, 0x01, 0x00, 0x09, 0x02, 0xa1, 0x01
        ]));
        assert!(has_mouse_collection(&[
            0x05, 0x0c, 0x0b, 0x02, 0x00, 0x01, 0x00, 0xa1, 0x01
        ]));
        assert!(!has_mouse_collection(&[0x05, 0x01, 0x09, 0x06, 0xa1, 0x01]));
        assert!(!has_mouse_collection(&[
            0x06, 0x00, 0xff, 0x09, 0x02, 0xa1, 0x01
        ]));
    }

    #[test]
    fn mouse_report_ids_leave_out_vendor_collections() {
        let receiver = [
            0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x02, 0x09, 0x01, 0xa1, 0x00, 0x81, 0x02, 0xc0, 0xc0,
            0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x10, 0x09, 0x01, 0x81, 0x00, 0x85, 0x11, 0x81,
            0x00, 0xc0,
        ];
        assert_eq!(mouse_report_ids(&receiver), Some(vec![0x02]));
        assert_eq!(
            mouse_report_ids(&[0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x09, 0x01, 0xa1, 0x00, 0x81, 0x02, 0xc0, 0xc0]),
            Some(vec![])
        );
        assert_eq!(mouse_report_ids(&[0x05, 0x01, 0x85, 0x02, 0x09, 0x02, 0xa1, 0x01, 0x81, 0x02, 0xc0]), Some(vec![0x02]));
        let keyboard_then_mouse = [
            0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x85, 0x01, 0x81, 0x00, 0xc0, 0x05, 0x01, 0x09, 0x02, 0xa1, 0x01,
            0x85, 0x02, 0x81, 0x02, 0xc0,
        ];
        assert_eq!(mouse_report_ids(&keyboard_then_mouse), Some(vec![0x02]));
        let pushed = [
            0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x09, 0x01, 0xa1, 0x00, 0x15, 0x81, 0x25, 0x7f, 0x75, 0x08, 0x95,
            0x02, 0x85, 0x01, 0xa4, 0x85, 0x02, 0x09, 0x30, 0x09, 0x31, 0x81, 0x06, 0xb4, 0x09, 0x30, 0x09, 0x31,
            0x81, 0x06, 0xc0, 0xc0,
        ];
        assert_eq!(mouse_report_ids(&pushed), Some(vec![0x01, 0x02]));
        assert_eq!(mouse_report_ids(&[0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x85, 0x01, 0x81, 0x00, 0xc0]), None);
    }

    #[test]
    fn keyboard_collections_are_parsed_not_pattern_matched() {
        assert!(has_keyboard_collection(&[
            0x05, 0x01, 0x85, 0x01, 0x09, 0x06, 0xa1, 0x01
        ]));
        assert!(has_keyboard_collection(&[
            0x06, 0x01, 0x00, 0x09, 0x06, 0xa1, 0x01
        ]));
        assert!(!has_keyboard_collection(&[0x05, 0x01, 0x09, 0x02, 0xa1, 0x01]));
        assert!(!has_keyboard_collection(&[
            0x06, 0x60, 0xff, 0x09, 0x61, 0xa1, 0x01
        ]));
        // A vendor-page detour popped back before the Keyboard collection:
        // the Push/Pop pair restores the Generic Desktop page in force.
        assert!(has_keyboard_collection(&[
            0x05, 0x01, 0xa4, 0x05, 0x0c, 0xb4, 0x09, 0x06, 0xa1, 0x01
        ]));
    }

    #[test]
    fn keyboard_report_ids_leave_out_vendor_collections() {
        // A VIA/QMK board: the boot keyboard's collection and a vendor
        // collection the keyboard check must not count.
        let via_board = [
            0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x85, 0x01, 0x81, 0x00, 0xc0,
            0x06, 0x60, 0xff, 0x09, 0x61, 0xa1, 0x01, 0x85, 0x10, 0x81, 0x00, 0xc0,
        ];
        assert_eq!(keyboard_report_ids(&via_board), Some(vec![0x01]));
        assert_eq!(mouse_report_ids(&via_board), None);
        assert_eq!(
            keyboard_report_ids(&[0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x01, 0x81, 0x00, 0xc0]),
            None
        );
    }

    #[test]
    fn rule_update_detection_distinguishes_missing_old_and_current_rules() {
        let root = std::env::temp_dir().join(format!("openmouse-udev-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let rule_path = root.join("69-openmouse-desktop.rules");
        let keyboard_helper = root.join("openmouse-desktop-is-keyboard");

        // No rule installed yet: fresh installs / --no-udev should not be treated as outdated.
        assert!(!rule_needs_update_at(&rule_path, &keyboard_helper));

        // Pre-keyboard rule without the keyboard helper.
        fs::write(&rule_path, format!(r#"SUBSYSTEM=="hidraw", PROGRAM="/bin/sh {HELPER_PATH} %S%p", TAG+="uaccess""#)).unwrap();
        assert!(rule_needs_update_at(&rule_path, &keyboard_helper));

        // Helper file exists, but the rule file still lacks an active keyboard entry.
        fs::write(&keyboard_helper, HELPER_KEYBOARD).unwrap();
        assert!(rule_needs_update_at(&rule_path, &keyboard_helper));

        // A commented-out keyboard rule does not count as active.
        fs::write(
            &rule_path,
            format!(
                "# SUBSYSTEM==\"hidraw\", PROGRAM=\"/bin/sh {KEYBOARD_HELPER_PATH} %S%p\", TAG+=\"uaccess\"\n"
            ),
        )
        .unwrap();
        assert!(rule_needs_update_at(&rule_path, &keyboard_helper));

        // Rule file references the keyboard helper, and the helper exists -> up to date.
        fs::write(&rule_path, rule_for(true, 1000)).unwrap();
        assert!(!rule_needs_update_at(&rule_path, &keyboard_helper));

        // Rule file references the keyboard helper, but the helper file is missing -> needs update.
        fs::remove_file(&keyboard_helper).unwrap();
        assert!(rule_needs_update_at(&rule_path, &keyboard_helper));

        let _ = fs::remove_dir_all(&root);
    }
}
