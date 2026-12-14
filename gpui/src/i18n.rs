//! Minimal interface localisation.
//!
//! English strings stay in the source as the keys: [`t`] looks the literal up
//! in the active language's table and falls back to the English text when a
//! translation is missing, so untranslated surfaces degrade gracefully
//! instead of showing blanks or keys. Adding a language means adding one
//! sorted table below and one [`Language`] variant; no call sites change.
//!
//! The active language is a process-global set from `Settings` at startup
//! and whenever the user switches it in Settings (the whole UI re-renders
//! on `cx.notify()`, so no restart is needed). The default preference,
//! [`Language::System`], follows the operating system's locale and is
//! resolved to a concrete language when applied.

use std::sync::atomic::{AtomicU8, Ordering};

/// Interface language preference: follow the system locale (the default),
/// or one of the languages the desktop app ships.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    System,
    English,
    SimplifiedChinese,
}

impl Language {
    /// Stable id persisted in `settings.json` (BCP 47 where one exists).
    pub fn as_str(self) -> &'static str {
        match self {
            Language::System => "system",
            Language::English => "en",
            Language::SimplifiedChinese => "zh-CN",
        }
    }

    pub fn parse(s: &str) -> Language {
        match s {
            "en" => Language::English,
            "zh-CN" | "zh" => Language::SimplifiedChinese,
            // "system", a missing value, or anything unknown: follow the OS.
            _ => Language::System,
        }
    }

    /// The language's own name, shown in the language picker. The system
    /// option is labelled in the active language.
    pub fn native_name(self) -> &'static str {
        match self {
            Language::System => t("Follow system"),
            Language::English => "English",
            Language::SimplifiedChinese => "简体中文",
        }
    }

    /// The concrete language this preference resolves to right now.
    fn resolved(self) -> Language {
        match self {
            Language::System => system_language(),
            concrete => concrete,
        }
    }

    pub const ALL: [Language; 3] = [
        Language::System,
        Language::English,
        Language::SimplifiedChinese,
    ];
}

/// Map a locale identifier (`zh_CN.UTF-8`, `zh-Hans-CN`, `en-US`, …) to a
/// shipped language. Any Chinese locale uses Simplified Chinese, the only
/// Chinese variant shipped; everything else falls back to English.
fn language_for_locale(locale: &str) -> Language {
    let locale = locale.trim().to_ascii_lowercase();
    if locale == "zh" || locale.starts_with("zh_") || locale.starts_with("zh-") {
        Language::SimplifiedChinese
    } else {
        Language::English
    }
}

/// Language from the Unix locale environment variables, in precedence
/// order `LC_ALL`, `LANGUAGE`, `LC_MESSAGES`, `LANG` (gettext gives
/// `LANGUAGE`, a colon-separated preference list, priority over `LANG`).
/// The first non-empty variable decides; an explicit `C`/`POSIX` locale
/// means English messages and stops the search instead of falling
/// through to a lower-precedence variable.
fn language_from_locale_vars(vars: impl Fn(&str) -> Option<String>) -> Option<Language> {
    for var in ["LC_ALL", "LANGUAGE", "LC_MESSAGES", "LANG"] {
        if let Some(value) = vars(var) {
            let first = value.split(':').next().unwrap_or_default().trim();
            if first.is_empty() {
                continue;
            }
            if first == "C" || first == "POSIX" {
                return Some(Language::English);
            }
            return Some(language_for_locale(first));
        }
    }
    None
}

/// The platform's own locale setting, without new dependencies:
/// `GetUserDefaultLocaleName` on Windows and `AppleLocale` on macOS
/// (GUI apps there often have no locale variables set). `None` on other
/// platforms, where the environment variables are the source.
fn native_system_language() -> Option<Language> {
    #[cfg(windows)]
    {
        // SAFETY: fixed-size buffer, the API writes at most `len` UTF-16
        // code units including the null terminator and returns the count.
        unsafe {
            extern "system" {
                fn GetUserDefaultLocaleName(
                    locale_name: *mut u16,
                    locale_name_len: i32,
                ) -> i32;
            }
            let mut buffer = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
            let written = GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32);
            if written > 1 {
                let name = String::from_utf16_lossy(&buffer[..(written - 1) as usize]);
                return Some(language_for_locale(&name));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleLocale"])
            .output()
        {
            if output.status.success() {
                return Some(language_for_locale(&String::from_utf8_lossy(
                    &output.stdout,
                )));
            }
        }
    }
    None
}

/// The operating system's preferred language: the platform locale setting
/// where one exists, otherwise the Unix locale environment variables.
fn system_language() -> Language {
    native_system_language()
        .or_else(|| language_from_locale_vars(|var| std::env::var(var).ok()))
        .unwrap_or(Language::English)
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set_language(language: Language) {
    let code = match language.resolved() {
        Language::SimplifiedChinese => 1,
        _ => 0,
    };
    CURRENT.store(code, Ordering::Relaxed);
}

/// The concrete language currently in effect (never [`Language::System`]).
pub fn language() -> Language {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Language::SimplifiedChinese,
        _ => Language::English,
    }
}

/// Translate a UI literal into the active language, falling back to the
/// English source text when no translation exists.
pub fn t(english: &'static str) -> &'static str {
    lookup(english).unwrap_or(english)
}

/// Like [`t`] for strings that are not `'static` (e.g. a `SharedString`
/// description): returns the translation when one exists.
pub fn lookup(english: &str) -> Option<&'static str> {
    let table = match language() {
        Language::SimplifiedChinese => ZH_CN,
        // English is the source language; `language()` never returns System.
        _ => return None,
    };
    table
        .binary_search_by(|(key, _)| key.cmp(&english))
        .ok()
        .map(|index| table[index].1)
}

/// Simplified Chinese translations, sorted by the English source string so
/// [`lookup`] can binary-search. Keep new entries in sort order (the test
/// below enforces it).
static ZH_CN: &[(&str, &str)] = &[
    ("\"Playing …\" while a game from your library is running.", "游戏库中的游戏运行时显示“Playing …”。"),
    ("+ New macro", "+ 新建宏"),
    ("A short, quiet chime once your mouse has accepted a change.", "鼠标接受更改后播放一声轻柔的提示音。"),
    ("A short, quiet chime with each on-screen notification.", "每次屏幕通知时播放一声轻柔的提示音。"),
    ("ASCII art backdrop", "ASCII 图案背景"),
    ("ASCII ink color (--ascii-color)", "ASCII 墨色（--ascii-color）"),
    ("About", "关于"),
    ("Accent color", "强调色"),
    ("Actions", "操作"),
    ("Active", "使用中"),
    ("Active drain", "使用耗电"),
    ("Active nav style (--nav-style)", "当前导航样式（--nav-style）"),
    ("Active ports", "活动端口"),
    ("Active:", "当前："),
    ("Actuation", "触发"),
    ("Actuation and rapid trigger", "触发与快速触发"),
    ("Actuation point", "触发点"),
    ("Add", "添加"),
    ("Add a game or app", "添加游戏或应用"),
    ("Add game or app", "添加游戏或应用"),
    ("Add it to OBS", "添加到 OBS"),
    ("Adjust the intensity of your wallpaper-derived colors.", "调整从壁纸提取的颜色强度。"),
    ("Advanced", "高级"),
    ("Alert threshold", "提醒阈值"),
    ("All", "全部"),
    ("All ports", "全部端口"),
    ("An example game is shown. A running game replaces it.", "当前显示的是示例游戏，运行中的游戏会替换它。"),
    ("Angle", "角度"),
    ("Appearance", "外观"),
    ("Appearance & motion", "外观与动效"),
    ("Appearance and app preferences", "外观与应用偏好设置"),
    ("Applied across headings, sidebar, buttons, and cards (--font-family).", "应用于标题、侧边栏、按钮和卡片（--font-family）。"),
    ("Apply", "应用"),
    ("Apply Changes", "应用更改"),
    ("Apply changes instantly", "立即应用更改"),
    ("Apply now", "立即应用"),
    ("Assign", "分配"),
    ("Auto-apply", "自动应用"),
    ("Automatic update checks", "自动检查更新"),
    ("Back", "返回"),
    ("Back to games", "返回游戏列表"),
    ("Backdrop gradient & image", "背景渐变与图片"),
    ("Background blur", "背景模糊"),
    ("Background opacity", "背景不透明度"),
    ("Backlight", "背光"),
    ("Bad checksum", "校验和错误"),
    ("Base UI font size (--font-size)", "界面基础字号（--font-size）"),
    ("Battery", "电池"),
    ("Battery history", "电池历史"),
    ("Become a sponsor", "成为赞助者"),
    ("Border opacity (--border-opacity)", "边框不透明度（--border-opacity）"),
    ("Border width (--border-width)", "边框宽度（--border-width）"),
    ("Brightness", "亮度"),
    ("Browse files…", "浏览文件…"),
    ("Browse image", "浏览图片"),
    ("Browse themes", "浏览主题"),
    ("Built With", "构建技术"),
    ("Buttons", "按键"),
    ("CPU", "CPU"),
    ("CSS editor", "CSS 编辑器"),
    ("Cancel", "取消"),
    ("Cancel changes", "放弃更改"),
    ("Card surface opacity (--card-opacity)", "卡片表面不透明度（--card-opacity）"),
    ("Cell size (--ascii-size)", "字符格大小（--ascii-size）"),
    ("Change it with the mouse on its cable", "请连接线缆后更改"),
    ("Change picture", "更换图片"),
    ("Changes are saved on the keyboard at once.", "更改会立即保存到键盘。"),
    ("Changes work at once and stay on the keyboard.", "更改立即生效并保存在键盘上。"),
    ("Changes work at once. Saving keeps them after the keyboard is unplugged.", "更改立即生效；保存后拔下键盘也不会丢失。"),
    ("Character ramp (--ascii-chars, lightest → densest, Unicode supported)", "字符梯度（--ascii-chars，由浅到密，支持 Unicode）"),
    ("Charge rate", "充电速率"),
    ("Charging", "充电中"),
    ("Check for newer releases at startup and every 6 hours.", "启动时及每 6 小时检查一次新版本。"),
    ("Check for updates", "检查更新"),
    ("Choose a theme and adjust the window backdrop.", "选择主题并调整窗口背景。"),
    ("Clear", "清除"),
    ("Clear filters", "清除筛选"),
    ("Clear gradient", "清除渐变"),
    ("Click a key to change it. Changed keys are in the accent colour.", "点击按键进行修改，已修改的按键会以主题色显示。"),
    ("Click any node to inspect its details · Pulse speed reflects polling rate · Plug or move a mouse to watch ports update live.", "点击任意节点查看详情 · 脉冲速度对应回报率 · 插入或移动鼠标可实时观察端口变化。"),
    ("Click here, then type. Each key is added as a press and a release.", "点击此处后输入，每个按键都会记录为按下与松开。"),
    ("Click keys to select them. Each shows its actuation point in mm.", "点击按键进行选择，每个按键都会显示其触发点（mm）。"),
    ("Close", "关闭"),
    ("Colors, font, ASCII & shape", "颜色、字体、ASCII 与形状"),
    ("Colour", "颜色"),
    ("Colour every key", "为每个按键上色"),
    ("Colour, for single-colour effects", "颜色（用于单色灯效）"),
    ("Community plugins will join this Marketplace in a future update.", "社区插件将在后续更新中加入此市场。"),
    ("Configure", "配置"),
    ("Connect", "连接"),
    ("Connected", "已连接"),
    ("Connected devices", "已连接设备"),
    ("Connected mouse", "已连接的鼠标"),
    ("Connecting…", "连接中…"),
    ("Contributors & Protocol Credits", "贡献者与协议致谢"),
    ("Copy", "复制"),
    ("Copy CSS", "复制 CSS"),
    ("Copy command", "复制命令"),
    ("Copy report", "复制报告"),
    ("Core palette", "核心色板"),
    ("Corner radius (--radius)", "圆角半径（--radius）"),
    ("Create theme", "创建主题"),
    ("Current game", "当前游戏"),
    ("Custom", "自定义"),
    ("Custom ASCII art", "自定义 ASCII 图案"),
    ("Custom CSS themes", "自定义 CSS 主题"),
    ("Custom background image (--bg-image)", "自定义背景图片（--bg-image）"),
    ("Dark", "深色"),
    ("Default", "默认"),
    ("Delete", "删除"),
    ("Device", "设备"),
    ("Devices", "设备"),
    ("Disabled", "已禁用"),
    ("Discard", "放弃"),
    ("Dismiss", "忽略"),
    ("Display the active wireless mouse's battery level in the tray icon and menu.", "在托盘图标和菜单中显示当前无线鼠标的电量。"),
    ("Done", "完成"),
    ("Driver ready, not yet confirmed on hardware", "驱动已就绪，尚未在真机上验证"),
    ("Drop shadows (--shadow)", "投影（--shadow）"),
    ("Duplicate", "复制一份"),
    ("Edit", "编辑"),
    ("Edit macro", "编辑宏"),
    ("Effect", "灯效"),
    ("Effect (the keyboard's own numbering)", "灯效（键盘自身编号）"),
    ("Enable", "启用"),
    ("Entrance & seed", "入场与种子"),
    ("Est. remaining", "预计剩余"),
    ("Est. to full", "预计充满"),
    ("Export", "导出"),
    ("Extended surface & semantic colors", "扩展表面与语义颜色"),
    ("Factory profiles", "出厂配置"),
    ("Fade reach (--ascii-reach)", "渐隐范围（--ascii-reach）"),
    ("Filter installed fonts…", "筛选已安装字体…"),
    ("Fix permissions", "修复权限"),
    ("Follow accent", "跟随主题色"),
    ("Follow system", "跟随系统"),
    ("Follows actuation", "跟随触发"),
    ("Forward", "前进"),
    ("Full list & progress", "完整列表与进度"),
    ("Fully charged", "已充满"),
    ("Fully charged alerts", "充满电提醒"),
    ("Game notifications", "游戏通知"),
    ("Games", "游戏"),
    ("Gaming surface", "游戏表面模式"),
    ("Gaming surface mode", "游戏表面模式"),
    ("General", "通用"),
    ("Gradient end", "渐变终点"),
    ("Gradient opacity", "渐变不透明度"),
    ("Gradient start", "渐变起点"),
    ("Held with the key", "按住时"),
    ("Help with finding what went wrong.", "帮助定位问题所在。"),
    ("How changes reach your mouse.", "更改如何写入你的鼠标。"),
    ("How the app looks.", "应用的外观。"),
    ("How the app starts.", "应用的启动方式。"),
    ("How the battery icon is drawn in the taskbar.", "任务栏中电池图标的绘制方式。"),
    ("Idle USB ports can sleep and cause brief wake-up stutters on wireless receivers. Disable it in Edit Power Plan > Advanced > USB settings > USB selective suspend.", "空闲的 USB 端口可能会休眠，导致无线接收器短暂唤醒卡顿。可在“编辑电源计划 > 高级 > USB 设置 > USB 选择性暂停”中禁用。"),
    ("Image fit", "图片填充"),
    ("Image opacity", "图片不透明度"),
    ("Import", "导入"),
    ("Import .ttf / .otf", "导入 .ttf / .otf"),
    ("In your list", "已在列表中"),
    ("Install & keep", "安装并保留"),
    ("Installed", "已安装"),
    ("Installed & custom fonts", "已安装与自定义字体"),
    ("Interface language. Applies immediately.", "界面语言，立即生效。"),
    ("It may still be in progress. Check the full list, or ask on Discord.", "可能仍在开发中。查看完整列表，或到 Discord 询问。"),
    ("Keep OpenMouse in the Dock. Turn off to run from the menu bar only.", "在 Dock 中保留 OpenMouse。关闭后仅在菜单栏运行。"),
    ("Keep the icon on the taskbar", "将图标固定在任务栏"),
    ("Key assignments", "按键分配"),
    ("Keys", "按键"),
    ("Language", "语言"),
    ("Last charged", "上次充电"),
    ("Launch on startup", "开机自启"),
    ("Launching installer and restarting…", "正在启动安装程序并重启…"),
    ("Layered behind the ASCII field for subtle glow or custom wallpaper textures.", "叠加在 ASCII 背景之后，营造微光或自定义壁纸纹理。"),
    ("Left button", "左键"),
    ("Left click", "左键单击"),
    ("Left-click rescue shortcut", "左键救援快捷键"),
    ("Licensed under GNU AGPL-3.0-or-later", "基于 GNU AGPL-3.0-or-later 许可证"),
    ("Lift-off distance", "静默高度"),
    ("Light", "浅色"),
    ("Lighting", "灯光"),
    ("Link X and Y", "联动 X 与 Y"),
    ("Linux needs a udev rule to let OpenMouse Desktop open supported mice. Fixing it asks for your password once.", "Linux 需要一条 udev 规则，才能让 OpenMouse Desktop 打开受支持的鼠标。修复时会要求输入一次密码。"),
    ("Live Port Map", "实时端口图"),
    ("Live press depth", "实时按压深度"),
    ("Live preview", "实时预览"),
    ("Live stats", "实时数据"),
    ("Live travel", "实时键程"),
    ("Logs and crash reports", "日志与崩溃报告"),
    ("Look for newly installed games again", "重新查找新安装的游戏"),
    ("Low battery alerts", "低电量提醒"),
    ("Lower the tint to reveal more of the desktop behind the window.", "降低着色，让窗口后的桌面透出来更多。"),
    ("Macro", "宏"),
    ("Macros", "宏"),
    ("Macro…", "宏…"),
    ("Magnetic buttons", "磁轴按键"),
    ("Marketplace", "市场"),
    ("Middle button", "中键"),
    ("Middle click", "中键单击"),
    ("Monospace font size (--mono-font-size)", "等宽字体字号（--mono-font-size）"),
    ("Monospace typeface", "等宽字体"),
    ("Mouse Health & Recommendations", "鼠标健康与建议"),
    ("Mouse access is blocked", "鼠标访问被阻止"),
    ("Move both axes together", "双轴同步移动"),
    ("Name", "名称"),
    ("Needs Discord running. Stays on, and connects the next time Discord starts.", "需要 Discord 正在运行。保持开启，下次 Discord 启动时自动连接。"),
    ("No USB mice or wireless mouse receivers detected.", "未检测到 USB 鼠标或无线鼠标接收器。"),
    ("No device found. Connect a mouse and it will appear here.", "未找到设备。连接鼠标后会显示在这里。"),
    ("No devices", "无设备"),
    ("No macros yet. A macro you make here can be used on any button.", "暂无宏。在这里创建的宏可用于任意按键。"),
    ("No release notes yet.", "暂无发行说明。"),
    ("None", "无"),
    ("Notification position", "通知位置"),
    ("Notifies once at or below this level, then resets after charging.", "电量降至该水平或以下时提醒一次，充电后重置。"),
    ("Off", "关"),
    ("On", "开"),
    ("On press", "按下时"),
    ("On release", "松开时"),
    ("On: every change is written to the mouse as you make it. Off: changes are held until you press Apply Changes in the bar at the bottom.", "开启：每次更改都会立即写入鼠标。关闭：更改会暂存，直到你点击底部栏的“应用更改”。"),
    ("Onboard memory mode", "板载内存模式"),
    ("Only while in focus", "仅在聚焦时"),
    ("Opacity (--ascii-opacity)", "不透明度（--ascii-opacity）"),
    ("Open OpenMouse automatically when you log in.", "登录后自动打开 OpenMouse。"),
    ("Open device", "打开设备"),
    ("Open folder", "打开文件夹"),
    ("Open-source libraries and protocols powering OpenMouse Desktop.", "为 OpenMouse Desktop 提供支持的开源库与协议。"),
    ("Open-source, driverless desktop configuration for gaming mice and keyboards - no bloat, no accounts, no telemetry.", "开源、免驱动的游戏鼠标与键盘桌面配置工具——无臃肿、无账号、无遥测。"),
    ("OpenMouse Marketplace", "OpenMouse 市场"),
    ("OpenMouse crashed. A report was saved on this computer; nothing was sent.", "OpenMouse 崩溃了。报告已保存在这台电脑上，未发送任何内容。"),
    ("OpenMouse stays free and independent thanks to the people and companies backing it.", "OpenMouse 能保持免费与独立，离不开支持它的人和公司。"),
    ("Optional overrides for cards, titlebar, status indicators, and inputs. Leave blank for auto.", "可选覆盖卡片、标题栏、状态指示器和输入框的样式，留空则自动。"),
    ("Or run it in a terminal", "或在终端中运行"),
    ("Origin / Falloff anchor (--ascii-origin)", "原点 / 衰减锚点（--ascii-origin）"),
    ("Our sponsors", "我们的赞助者"),
    ("Override the theme's accent, or reset to use the theme's own.", "覆盖主题的强调色，或重置为主题自带颜色。"),
    ("Overview", "概览"),
    ("PLAYING A GAME", "游戏运行中"),
    ("Part", "部件"),
    ("Pattern (--ascii-pattern)", "图案（--ascii-pattern）"),
    ("Pattern scale (--ascii-scale)", "图案缩放（--ascii-scale）"),
    ("Per-key colours", "逐键颜色"),
    ("Performance", "性能"),
    ("Pick keys, choose a colour and colour them. The keyboard shows these with the Custom effect, which is switched on for you.", "选择按键、挑选颜色并为其上色。键盘会以“自定义”灯效显示，已为你自动开启。"),
    ("Pick one that's open right now.", "选择一个当前打开的窗口。"),
    ("Play a sound", "播放声音"),
    ("Plug mice directly into CPU-wired ports for the lowest latency and cleanest 4K/8KHz polling.", "将鼠标直接插入 CPU 直连端口，以获得最低延迟和最纯净的 4K/8KHz 回报率。"),
    ("Plugins", "插件"),
    ("Polling rate", "回报率"),
    ("Preview", "预览"),
    ("Procedural noise, digital rain, waves, contours, or your own custom ASCII art.", "程序噪声、数字雨、波浪、等高线，或你自己的 ASCII 图案。"),
    ("Profiles", "配置"),
    ("Quick Guide", "快速指南"),
    ("Quick settings", "快捷设置"),
    ("Rapid trigger", "快速触发"),
    ("Read DPI stages", "读取 DPI 档位"),
    ("Read again", "重新读取"),
    ("Receiver", "接收器"),
    ("Receiver buttons", "接收器按键"),
    ("Receiver lighting", "接收器灯光"),
    ("Recheck", "重新检查"),
    ("Reconnect", "重新连接"),
    ("Refresh receiver", "刷新接收器"),
    ("Release notes", "发行说明"),
    ("Release point", "释放点"),
    ("Remove", "移除"),
    ("Remove from this button", "从此按键移除"),
    ("Rename", "重命名"),
    ("Required tokens. Enter any hex, rgb(), or hsl() value.", "必填变量。可输入任意 hex、rgb() 或 hsl() 值。"),
    ("Reset", "重置"),
    ("Reset name", "重置名称"),
    ("Reset picture", "重置图片"),
    ("Restore", "恢复"),
    ("Retry", "重试"),
    ("Revert", "还原"),
    ("Right button", "右键"),
    ("Right click", "右键单击"),
    ("Samples:", "示例："),
    ("Save", "保存"),
    ("Save & Apply", "保存并应用"),
    ("Save & Publish", "保存并发布"),
    ("Save to keyboard", "保存到键盘"),
    ("Saved in a clean /* @ascii ... */ block inside the CSS file.", "保存在 CSS 文件内整洁的 /* @ascii ... */ 块中。"),
    ("Saved only on this computer. Nothing is sent.", "仅保存在本机，不会发送任何内容。"),
    ("Scroll down", "滚轮下滚"),
    ("Scroll up", "滚轮上滚"),
    ("Search", "搜索"),
    ("Search brand or model", "搜索品牌或型号"),
    ("Selected keys", "已选按键"),
    ("Sensitivity (DPI)", "灵敏度（DPI）"),
    ("Separate", "独立"),
    ("Serves an overlay page to OBS from this computer only (127.0.0.1).", "仅从本机（127.0.0.1）向 OBS 提供叠加页面。"),
    ("Setting", "设置项"),
    ("Settings", "设置"),
    ("Shape, borders & density", "形状、边框与密度"),
    ("Show a message on screen when a game with a profile launches or closes. Appears over the game without taking focus.", "当带有配置的游戏启动或关闭时在屏幕上显示消息。消息会浮在游戏上方，不抢焦点。"),
    ("Show an on-screen notice when a charging mouse reaches 100%.", "充电中的鼠标达到 100% 时显示屏幕通知。"),
    ("Show an on-screen warning when a wireless mouse drops to or below your threshold.", "无线鼠标电量降至阈值或以下时显示屏幕警告。"),
    ("Show battery in system tray", "在系统托盘显示电量"),
    ("Show icon in Dock", "在 Dock 中显示图标"),
    ("Show report", "显示报告"),
    ("Show the tray icon next to the clock instead of behind the ^ arrow.", "将托盘图标显示在时钟旁，而不是隐藏在 ^ 箭头后。"),
    ("Showing now", "正在显示"),
    ("Sidebar backdrop opacity (--sidebar-opacity)", "侧边栏背景不透明度（--sidebar-opacity）"),
    ("Sidebar width (--sidebar-width)", "侧边栏宽度（--sidebar-width）"),
    ("Sign in with Discord to publish", "使用 Discord 登录以发布"),
    ("Sign out", "退出登录"),
    ("Slots in use", "已用槽位"),
    ("Soften the desktop behind the window. Dragging the window may stutter.", "柔化窗口后的桌面。拖动窗口时可能会卡顿。"),
    ("Soften the desktop behind the window. The system controls blur strength.", "柔化窗口后的桌面。模糊强度由系统控制。"),
    ("Sound when a change is saved", "保存更改时播放声音"),
    ("Speed", "速度"),
    ("Standard", "标准"),
    ("Start from:", "起始于："),
    ("Status", "状态"),
    ("Stored profiles", "已存储配置"),
    ("Supported devices", "支持的设备"),
    ("Surface mode", "表面模式"),
    ("Surfaces & sidebar", "表面与侧边栏"),
    ("Switch", "切换"),
    ("Switch to Onboard memory mode", "切换到板载内存模式"),
    ("System Mono default", "系统等宽字体（默认）"),
    ("System UI default", "系统界面字体（默认）"),
    ("Taskbar battery icon, low-battery alerts, and on-screen notifications.", "任务栏电池图标、低电量提醒与屏幕通知。"),
    ("Test", "测试"),
    ("The people and open-source projects behind OpenMouse and its device protocols.", "OpenMouse 及其设备协议背后的人与开源项目。"),
    ("Theme", "主题"),
    ("Theme details", "主题详情"),
    ("Themes", "主题"),
    ("Themes folder", "主题文件夹"),
    ("This mouse reports its polling rate but doesn't let it be changed.", "此鼠标会报告回报率，但不允许更改。"),
    ("This mouse stores On press and On release. Leave While holding empty.", "此鼠标存储“按下时”和“松开时”两个动作，请将“按住时”留空。"),
    ("This preset fixes the curve. Choose Custom to edit it.", "此预设会固定曲线。选择“自定义”可编辑。"),
    ("Toggle plays while OpenMouse is running.", "OpenMouse 运行时切换播放。"),
    ("Transparent", "透明"),
    ("Tray & notifications", "托盘与通知"),
    ("Tray icon theme", "托盘图标主题"),
    ("Troubleshooting", "故障排查"),
    ("Try again", "重试"),
    ("Turn off for crisp flat / terminal aesthetics.", "关闭以获得清晰的扁平 / 终端风格。"),
    ("Type", "类型"),
    ("UI density (--density)", "界面密度（--density）"),
    ("UI typeface", "界面字体"),
    ("USB Routing", "USB 路由"),
    ("Updates", "更新"),
    ("Use", "使用"),
    ("Use default", "使用默认"),
    ("Use for all steps", "应用于所有步骤"),
    ("Used by ASCII art, the CSS editor, and telemetry (--mono-font-family).", "用于 ASCII 图案、CSS 编辑器和遥测（--mono-font-family）。"),
    ("Verified by OpenMouse", "经 OpenMouse 验证"),
    ("Verifying SHA-256 checksum…", "正在验证 SHA-256 校验和…"),
    ("Vibrancy", "鲜艳度"),
    ("View license", "查看许可证"),
    ("View release", "查看发行版"),
    ("Waiting…", "等待中…"),
    ("Which corner of the screen notifications appear in.", "通知出现在屏幕的哪个角落。"),
    ("While holding", "按住时"),
    ("Windows USB Selective Suspend is enabled", "Windows USB 选择性暂停已启用"),
    ("Working…", "处理中…"),
    ("Writing to the mouse…", "正在写入鼠标…"),
    ("You have unsaved changes", "你有未保存的更改"),
    ("Your custom themes", "你的自定义主题"),
    ("Your installed version and release history", "你已安装的版本与发行历史"),
    ("Your mouse's current DPI and polling rate.", "你的鼠标当前的 DPI 与回报率。"),
    ("Your mouse's name, e.g. PRO X SUPERLIGHT 2c.", "你的鼠标名称，例如 PRO X SUPERLIGHT 2c。"),
    ("active", "使用中"),
    ("by OpenMouse · Built-in", "由 OpenMouse 提供 · 内置"),
    ("charging", "充电中"),
    ("✓ On this button", "✓ 已在此按键"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_sorted_and_unique() {
        for table in [ZH_CN] {
            for pair in table.windows(2) {
                assert!(
                    pair[0].0 < pair[1].0,
                    "out of order: {:?} >= {:?}",
                    pair[0].0,
                    pair[1].0
                );
            }
        }
    }

    #[test]
    fn english_falls_back_to_source() {
        set_language(Language::English);
        assert_eq!(t("Settings"), "Settings");
        set_language(Language::SimplifiedChinese);
        assert_eq!(t("Settings"), "设置");
        assert_eq!(t("No such string"), "No such string");
        set_language(Language::English);
    }

    #[test]
    fn language_ids_round_trip() {
        for language in Language::ALL {
            assert_eq!(Language::parse(language.as_str()), language);
        }
        assert_eq!(Language::default(), Language::System);
        assert_eq!(Language::parse(""), Language::System);
        assert_eq!(Language::parse("fr"), Language::System);
    }

    #[test]
    fn locales_map_to_shipped_languages() {
        for locale in ["zh", "zh_CN.UTF-8", "zh-Hans-CN", "zh-TW", "ZH_cn"] {
            assert_eq!(
                language_for_locale(locale),
                Language::SimplifiedChinese,
                "{locale}"
            );
        }
        for locale in ["en", "en_US.UTF-8", "en-GB", "fr_FR", "C", ""] {
            assert_eq!(language_for_locale(locale), Language::English, "{locale}");
        }
    }

    #[test]
    fn locale_variable_precedence() {
        let vars = |pairs: &[(&str, &str)]| {
            let pairs: Vec<(String, String)> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| k == name)
                    .map(|(_, v)| v.clone())
            }
        };
        // LANGUAGE beats LANG, as in gettext.
        assert_eq!(
            language_from_locale_vars(vars(&[
                ("LANG", "en_US.UTF-8"),
                ("LANGUAGE", "zh_CN:en"),
            ])),
            Some(Language::SimplifiedChinese)
        );
        // An explicit C locale stops the search with English.
        assert_eq!(
            language_from_locale_vars(vars(&[("LC_ALL", "C"), ("LANG", "zh_CN.UTF-8")])),
            Some(Language::English)
        );
        // LC_ALL beats everything else.
        assert_eq!(
            language_from_locale_vars(vars(&[
                ("LC_ALL", "zh_CN.UTF-8"),
                ("LANGUAGE", "en"),
            ])),
            Some(Language::SimplifiedChinese)
        );
        // Empty values fall through; no variables means no opinion.
        assert_eq!(
            language_from_locale_vars(vars(&[("LC_ALL", ""), ("LANG", "zh_CN.UTF-8")])),
            Some(Language::SimplifiedChinese)
        );
        assert_eq!(language_from_locale_vars(vars(&[])), None);
    }
}
