// 12-locale UI string catalog (Doc 10).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocaleInfo {
    pub code: &'static str,
    pub native_name: &'static str,
    pub english_name: &'static str,
}

pub const LOCALES: &[LocaleInfo] = &[
    LocaleInfo { code: "en", native_name: "English", english_name: "English" },
    LocaleInfo { code: "pt", native_name: "Português", english_name: "Portuguese" },
    LocaleInfo { code: "es", native_name: "Español", english_name: "Spanish" },
    LocaleInfo { code: "fr", native_name: "Français", english_name: "French" },
    LocaleInfo { code: "de", native_name: "Deutsch", english_name: "German" },
    LocaleInfo { code: "zh", native_name: "中文", english_name: "Chinese" },
    LocaleInfo { code: "ja", native_name: "日本語", english_name: "Japanese" },
    LocaleInfo { code: "ko", native_name: "한국어", english_name: "Korean" },
    LocaleInfo { code: "ru", native_name: "Русский", english_name: "Russian" },
    LocaleInfo { code: "vi", native_name: "Tiếng Việt", english_name: "Vietnamese" },
    LocaleInfo { code: "ar", native_name: "العربية", english_name: "Arabic" },
    LocaleInfo { code: "tr", native_name: "Türkçe", english_name: "Turkish" },
];

pub fn locale_name(code: &str) -> &'static str {
    LOCALES.iter().find(|l| l.code == code).map(|l| l.native_name).unwrap_or("English")
}

fn get_translation(locale: &str, key: &str) -> Option<&'static str> {
    let t = match locale {
        "pt" => match key {
            "nav.devices" => "Dispositivos", "nav.profiles" => "Perfis", "nav.lab" => "Laboratório",
            "nav.settings" => "Configurações", "nav.usb_routing" => "Roteamento USB",
            "action.rescan" => "Reescanear", "action.apply" => "Aplicar", "action.discard" => "Descartar",
            "action.reset" => "Redefinir", "action.share" => "Compartilhar", "action.configure" => "Configurar",
            "action.close" => "Fechar", "status.connected" => "Conectado", "status.asleep" => "Em suspensão",
            "status.offline" => "Desconectado", "header.devices_home" => "Início de Dispositivos",
            "header.games_apps" => "Jogos e Aplicativos", "header.hardware_lab" => "Laboratório de Hardware",
            "header.settings" => "Configurações", "header.usb_routing" => "Matriz de Roteamento USB",
            "footer.whats_new" => "Novidades", "footer.help" => "Ajuda", "footer.daemon" => "Daemon Ativo",
            _ => return None,
        },
        "es" => match key {
            "nav.devices" => "Dispositivos", "nav.profiles" => "Perfiles", "nav.lab" => "Laboratorio",
            "nav.settings" => "Ajustes", "nav.usb_routing" => "Enrutamiento USB",
            "action.rescan" => "Reescáner", "action.apply" => "Aplicar", "action.discard" => "Descartar",
            "action.reset" => "Restablecer", "action.share" => "Compartir", "action.configure" => "Configurar",
            "action.close" => "Cerrar", "status.connected" => "Conectado", "status.asleep" => "Suspendido",
            "status.offline" => "Desconectado", "header.devices_home" => "Inicio de Dispositivos",
            "header.games_apps" => "Juegos y Aplicaciones", "header.hardware_lab" => "Laboratorio de Hardware",
            "header.settings" => "Ajustes", "header.usb_routing" => "Matriz de Enrutamiento USB",
            "footer.whats_new" => "Novedades", "footer.help" => "Ayuda", "footer.daemon" => "Daemon Activo",
            _ => return None,
        },
        "fr" => match key {
            "nav.devices" => "Appareils", "nav.profiles" => "Profils", "nav.lab" => "Labo",
            "nav.settings" => "Paramètres", "nav.usb_routing" => "Routage USB",
            "action.rescan" => "Reanalyser", "action.apply" => "Appliquer", "action.discard" => "Ignorer",
            "action.reset" => "Réinitialiser", "action.share" => "Partager", "action.configure" => "Configurer",
            "action.close" => "Fermer", "status.connected" => "Connecté", "status.asleep" => "En veille",
            "status.offline" => "Hors ligne", "header.devices_home" => "Accueil Appareils",
            "header.games_apps" => "Jeux et Applications", "header.hardware_lab" => "Laboratoire Matériel",
            "header.settings" => "Paramètres", "header.usb_routing" => "Matrice de Routage USB",
            "footer.whats_new" => "Nouveautés", "footer.help" => "Aide", "footer.daemon" => "Daemon Actif",
            _ => return None,
        },
        "de" => match key {
            "nav.devices" => "Geräte", "nav.profiles" => "Profile", "nav.lab" => "Labor",
            "nav.settings" => "Einstellungen", "nav.usb_routing" => "USB-Routing",
            "action.rescan" => "Erneut scannen", "action.apply" => "Anwenden", "action.discard" => "Verwerfen",
            "action.reset" => "Zurücksetzen", "action.share" => "Teilen", "action.configure" => "Konfigurieren",
            "action.close" => "Schließen", "status.connected" => "Verbunden", "status.asleep" => "Ruhezustand",
            "status.offline" => "Offline", "header.devices_home" => "Geräteübersicht",
            "header.games_apps" => "Spiele & Apps", "header.hardware_lab" => "Hardware-Labor",
            "header.settings" => "Einstellungen", "header.usb_routing" => "USB-Routing-Matrix",
            "footer.whats_new" => "Neuigkeiten", "footer.help" => "Hilfe", "footer.daemon" => "Daemon aktiv",
            _ => return None,
        },
        "zh" => match key {
            "nav.devices" => "设备", "nav.profiles" => "配置文件", "nav.lab" => "实验室",
            "nav.settings" => "设置", "nav.usb_routing" => "USB 路由",
            "action.rescan" => "重新扫描", "action.apply" => "应用", "action.discard" => "丢弃",
            "action.reset" => "重置", "action.share" => "分享", "action.configure" => "配置",
            "action.close" => "关闭", "status.connected" => "已连接", "status.asleep" => "睡眠中",
            "status.offline" => "离线", "header.devices_home" => "设备主页",
            "header.games_apps" => "游戏与应用", "header.hardware_lab" => "硬件实验室",
            "header.settings" => "系统设置", "header.usb_routing" => "USB 路由矩阵",
            "footer.whats_new" => "更新日志", "footer.help" => "帮助", "footer.daemon" => "后台服务运行中",
            _ => return None,
        },
        "ja" => match key {
            "nav.devices" => "デバイス", "nav.profiles" => "プロファイル", "nav.lab" => "ラボ",
            "nav.settings" => "設定", "nav.usb_routing" => "USBルーティング",
            "action.rescan" => "再スキャン", "action.apply" => "適用", "action.discard" => "破棄",
            "action.reset" => "リセット", "action.share" => "共有", "action.configure" => "構成",
            "action.close" => "閉じる", "status.connected" => "接続済み", "status.asleep" => "スリープ中",
            "status.offline" => "オフライン", "header.devices_home" => "デバイスホーム",
            "header.games_apps" => "ゲーム & アプリ", "header.hardware_lab" => "ハードウェアラボ",
            "header.settings" => "設定", "header.usb_routing" => "USBルーティングマトリックス",
            "footer.whats_new" => "新着情報", "footer.help" => "ヘルプ", "footer.daemon" => "常駐サービス稼働中",
            _ => return None,
        },
        "ko" => match key {
            "nav.devices" => "디바이스", "nav.profiles" => "프로필", "nav.lab" => "실험실",
            "nav.settings" => "설정", "nav.usb_routing" => "USB 라우팅",
            "action.rescan" => "다시 검색", "action.apply" => "적용", "action.discard" => "변경 취소",
            "action.reset" => "초기화", "action.share" => "공유", "action.configure" => "구성",
            "action.close" => "닫기", "status.connected" => "연결됨", "status.asleep" => "절전 중",
            "status.offline" => "오프라인", "header.devices_home" => "디바이스 홈",
            "header.games_apps" => "게임 및 앱", "header.hardware_lab" => "하드웨어 실험실",
            "header.settings" => "설정", "header.usb_routing" => "USB 라우팅 매트릭스",
            "footer.whats_new" => "새로운 기능", "footer.help" => "도움말", "footer.daemon" => "데몬 실행 중",
            _ => return None,
        },
        "ru" => match key {
            "nav.devices" => "Устройства", "nav.profiles" => "Профили", "nav.lab" => "Лаборатория",
            "nav.settings" => "Настройки", "nav.usb_routing" => "USB-маршрутизация",
            "action.rescan" => "Пересканировать", "action.apply" => "Применить", "action.discard" => "Отменить",
            "action.reset" => "Сбросить", "action.share" => "Поделиться", "action.configure" => "Настроить",
            "action.close" => "Закрыть", "status.connected" => "Подключено", "status.asleep" => "Спит",
            "status.offline" => "Не в сети", "header.devices_home" => "Главная устройств",
            "header.games_apps" => "Игры и приложения", "header.hardware_lab" => "Аппаратная лаборатория",
            "header.settings" => "Настройки", "header.usb_routing" => "Матрица USB-маршрутизации",
            "footer.whats_new" => "Что нового", "footer.help" => "Справка", "footer.daemon" => "Демон активен",
            _ => return None,
        },
        "vi" => match key {
            "nav.devices" => "Thiết bị", "nav.profiles" => "Hồ sơ", "nav.lab" => "Phòng thí nghiệm",
            "nav.settings" => "Cài đặt", "nav.usb_routing" => "Định tuyến USB",
            "action.rescan" => "Quét lại", "action.apply" => "Áp dụng", "action.discard" => "Hủy bỏ",
            "action.reset" => "Đặt lại", "action.share" => "Chia sẻ", "action.configure" => "Cấu hình",
            "action.close" => "Đóng", "status.connected" => "Đã kết nối", "status.asleep" => "Đang ngủ",
            "status.offline" => "Ngoại tuyến", "header.devices_home" => "Trang chủ thiết bị",
            "header.games_apps" => "Trò chơi & Ứng dụng", "header.hardware_lab" => "Phòng thí nghiệm phần cứng",
            "header.settings" => "Cài đặt", "header.usb_routing" => "Ma trận định tuyến USB",
            "footer.whats_new" => "Có gì mới", "footer.help" => "Trợ giúp", "footer.daemon" => "Tiến trình nền hoạt động",
            _ => return None,
        },
        "ar" => match key {
            "nav.devices" => "الأجهزة", "nav.profiles" => "الملفات الشخصية", "nav.lab" => "المختبر",
            "nav.settings" => "الإعدادات", "nav.usb_routing" => "توجيه USB",
            "action.rescan" => "إعادة المسح", "action.apply" => "تطبيق", "action.discard" => "تجاهل",
            "action.reset" => "إعادة تعيين", "action.share" => "مشاركة", "action.configure" => "تهيئة",
            "action.close" => "إغلاق", "status.connected" => "متصل", "status.asleep" => "في وضع السكون",
            "status.offline" => "غير متصل", "header.devices_home" => "الرئيسية للأجهزة",
            "header.games_apps" => "الألعاب والتطبيقات", "header.hardware_lab" => "مختبر العتاد",
            "header.settings" => "الإعدادات", "header.usb_routing" => "مصفوفة توجيه USB",
            "footer.whats_new" => "ما الجديد", "footer.help" => "مساعدة", "footer.daemon" => "الخدمة نشطة",
            _ => return None,
        },
        "tr" => match key {
            "nav.devices" => "Cihazlar", "nav.profiles" => "Profiller", "nav.lab" => "Laboratuvar",
            "nav.settings" => "Ayarlar", "nav.usb_routing" => "USB Yönlendirme",
            "action.rescan" => "Yeniden Tara", "action.apply" => "Uygula", "action.discard" => "Vazgeç",
            "action.reset" => "Sıfırla", "action.share" => "Paylaş", "action.configure" => "Yapılandır",
            "action.close" => "Kapat", "status.connected" => "Bağlı", "status.asleep" => "Uykuda",
            "status.offline" => "Çevrimdışı", "header.devices_home" => "Cihazlar Ana Sayfası",
            "header.games_apps" => "Oyunlar ve Uygulamalar", "header.hardware_lab" => "Donanım Laboratuvarı",
            "header.settings" => "Ayarlar", "header.usb_routing" => "USB Yönlendirme Matrisi",
            "footer.whats_new" => "Yenilikler", "footer.help" => "Yardım", "footer.daemon" => "Arka Plan Servisi Aktif",
            _ => return None,
        },
        _ => match key {
            "nav.devices" => "Devices", "nav.profiles" => "Profiles", "nav.lab" => "Lab",
            "nav.settings" => "Settings", "nav.usb_routing" => "USB Routing",
            "action.rescan" => "Rescan", "action.apply" => "Apply", "action.discard" => "Discard",
            "action.reset" => "Reset", "action.share" => "Share", "action.configure" => "Configure",
            "action.close" => "Close", "status.connected" => "Connected", "status.asleep" => "Asleep",
            "status.offline" => "Offline", "header.devices_home" => "Devices Home",
            "header.games_apps" => "Games & Apps", "header.hardware_lab" => "Hardware Lab",
            "header.settings" => "Settings", "header.usb_routing" => "USB Routing Matrix",
            "footer.whats_new" => "What's New", "footer.help" => "Help", "footer.daemon" => "Daemon Active",
            _ => return None,
        },
    };
    Some(t)
}

pub fn tr(locale: &str, key: &'static str) -> &'static str {
    get_translation(locale, key).unwrap_or_else(|| {
        if locale != "en" {
            get_translation("en", key).unwrap_or(key)
        } else {
            key
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_12_locales_unique() {
        assert_eq!(LOCALES.len(), 12);
        let mut codes = Vec::new();
        for loc in LOCALES {
            assert!(!codes.contains(&loc.code));
            codes.push(loc.code);
        }
    }

    #[test]
    fn test_all_locales_translate_nav() {
        for loc in LOCALES {
            let devices = tr(loc.code, "nav.devices");
            let settings = tr(loc.code, "nav.settings");
            assert!(!devices.is_empty());
            assert!(!settings.is_empty());
        }
    }

    #[test]
    fn test_fallbacks() {
        assert_eq!(tr("unknown-locale", "nav.devices"), "Devices");
        assert_eq!(tr("en", "unknown.key.foo"), "unknown.key.foo");
        assert_eq!(locale_name("fr"), "Français");
        assert_eq!(locale_name("unknown"), "English");
    }
}
