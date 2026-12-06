import QtQuick
import Quickshell

PanelWindow {
    id: osd
    anchors.bottom: true
    anchors.horizontalCenter: true
    margins.bottom: 48
    implicitWidth: osdLabel.implicitWidth + 36
    implicitHeight: 40
    color: "transparent"
    visible: false

    Rectangle {
        anchors.fill: parent
        radius: 12
        color: OpenMouseService.osdColor
        border.color: OpenMouseService.osdBorderColor
        border.width: 1

        Text {
            id: osdLabel
            anchors.centerIn: parent
            color: OpenMouseService.textColor
            font.pixelSize: 13
            text: ""
        }
    }

    Timer {
        id: hideTimer
        interval: 1800
        onTriggered: osd.visible = false
    }

    Connections {
        target: OpenMouseService
        function onLastEventChanged() {
            const ev = OpenMouseService.lastEvent;
            let msg = "";
            if (ev === "dpi_changed")
                msg = OpenMouseService.deviceName + "  ·  " + OpenMouseService.dpi + " DPI · " + OpenMouseService.pollingHz + " Hz";
            else if (ev === "profile_applied")
                msg = "Profile applied: " + OpenMouseService.activeGame;
            else if (ev === "battery_low")
                msg = "Low battery: " + OpenMouseService.batteryPct + "%";
            if (msg !== "") {
                osdLabel.text = msg;
                osd.visible = true;
                hideTimer.restart();
            }
        }
    }
}
