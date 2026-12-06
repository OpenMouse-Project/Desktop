import QtQuick
import QtQuick.Layouts
import Quickshell.Widgets

Rectangle {
    id: pill
    implicitWidth: label.implicitWidth + 20
    implicitHeight: 26
    radius: 13
    color: OpenMouseService.lowBattery ? OpenMouseService.dangerColor : (OpenMouseService.connected ? OpenMouseService.surfaceColor : "transparent")
    visible: OpenMouseService.connected

    Text {
        id: label
        anchors.centerIn: parent
        color: OpenMouseService.lowBattery ? "#ffffff" : OpenMouseService.textColor
        font.pixelSize: 12
        text: OpenMouseService.batteryPct >= 0
            ? ("\u{F0DFD} " + OpenMouseService.batteryPct + "%")
            : ("\u{F0DFD} Wired")
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: OpenMouseService.openApp()
    }
}
