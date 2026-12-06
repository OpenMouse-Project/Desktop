pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
    id: root
    property bool connected: false
    property string deviceName: ""
    property int batteryPct: -1
    property bool charging: false
    property int dpi: 0
    property int pollingHz: 0
    property string activeGame: ""
    property int lowBatteryThreshold: 20
    property string lastEvent: ""
    // Theme-overridable surface colors (defaults = Catppuccin Mocha tint).
    property color surfaceColor: "#2a2f3a"
    property color dangerColor: "#c95454"
    property color textColor: "#cdd6f4"
    property color osdColor: "#1e1e2ecc"
    property color osdBorderColor: "#89b4fa66"
    readonly property bool lowBattery: connected && batteryPct >= 0 && batteryPct <= lowBatteryThreshold

    Process {
        id: watchProc
        command: ["omctl", "status", "--watch"]
        running: true
        stdout: SplitParser {
            onRead: line => {
                try {
                    const d = JSON.parse(line);
                    root.connected = !!d.connected;
                    if (!root.connected) {
                        root.lastEvent = "";
                    }
                    root.deviceName = d.device_name || "";
                    root.batteryPct = (d.battery_pct !== null && d.battery_pct !== undefined) ? d.battery_pct : -1;
                    root.charging = !!d.charging;
                    root.dpi = d.dpi || 0;
                    root.pollingHz = d.polling_hz || 0;
                    root.activeGame = d.active_game || "";
                    root.lowBatteryThreshold = d.low_battery_threshold ?? root.lowBatteryThreshold;
                    if (d.event) root.lastEvent = d.event;
                } catch (e) {}
            }
        }
    }

    function openApp() {
        Quickshell.execDetached(["openmouse"]);
    }
}
