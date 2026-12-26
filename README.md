# Notch

Eine Notch wie am Mac für **Linux und Windows**, geschrieben in Rust.
*A macOS style notch for Linux and Windows. The interface is in German.*

![Notch](docs/screenshot.png)

Fahr mit der Maus darauf oder klick sie an. Mit dem Mausrad blätterst du durch die Seiten:
Musik und Uhr, Songtext, Kalender, Wetter, System, Akku, Downloads.

- **Rechtsklick** (oder das Symbol neben der Uhr): Einstellungen. Größe, Tempo, Breite,
  Wetterort, Reihenfolge der Seiten.
- **Mittelklick** auf die geschlossene Notch: Play / Pause.

> **Stand:** Unter Linux (KDE Plasma) und Windows 11 getestet.

## Installieren (Linux)

Lade `notch-linux-x86_64.tar.gz` aus den [Releases](https://github.com/l1onm4n/notch/releases/latest), dann:

```bash
tar xzf notch-linux-x86_64.tar.gz
```

```bash
./notch/install.sh --autostart
```

Ohne `--autostart` startet Notch nicht beim Anmelden, `--uninstall` entfernt es wieder.
Es braucht einen 64-Bit-PC mit glibc ab 2.39 (z. B. Ubuntu 24.04, Debian 13, Fedora 40).

## Installieren (Windows)

Lade `notch-windows-x86_64.exe` aus den [Releases](https://github.com/l1onm4n/notch/releases/latest)
und starte sie, eine Installation ist nicht nötig. Die Datei ist nicht signiert, deshalb kann Windows
beim ersten Start warnen: „Weitere Informationen", dann „Trotzdem ausführen".

Soll Notch beim Anmelden starten, leg eine Verknüpfung in den Autostart-Ordner
(`Win+R`, dann `shell:startup`). Beenden: Rechtsklick auf das Symbol neben der Uhr.

Öffnet die Notch ohne Animation, sind in Windows die Animationseffekte ausgeschaltet. Setz dann in den
Einstellungen der Notch den Haken bei „Animieren, auch wenn Windows Animationen ausschaltet".

## Bauen

Du brauchst [Rust](https://rustup.rs) ab Version 1.95.

```bash
cargo build --release
```

Das Programm liegt danach unter `target/release/notch` (Windows: `notch.exe`).

## Unterschiede

| | Linux | Windows |
|---|---|---|
| Musik | alle Player mit MPRIS | alles, was in der Windows-Medienanzeige erscheint |
| Akku | Laptop und Geräte, die ihren Stand melden | nur der Laptop |
| Temperatur | wenn der Rechner Sensoren meldet | oft nicht verfügbar, dann steht dort „–" |

- Unter Linux läuft die Notch über X11, unter Wayland also über XWayland.
- Das Symbol neben der Uhr braucht unter GNOME die Erweiterung *AppIndicator*.
- Die Balken neben der Musik sind eine Animation, sie folgen nicht dem Ton.

## Verbrauch

Gemessen unter Windows 11 (Core i5-12400F, RTX 4060 Ti, Bildschirm mit 240 Hz):

| Zustand | Prozessor gesamt | Grafikkarte | Arbeitsspeicher |
|---|---|---|---|
| Ruhe, keine bewegten Balken | unter 0,1 % | 0 % | rund 35 MB |
| Musik läuft, Notch geschlossen | rund 2 % | rund 2 % | rund 40 MB |
| Musik läuft, Player offen | rund 2 % | rund 2 % | rund 40 MB |
| Seite „System" offen | rund 0,1 % | 0 % | rund 45 MB |

Die Last bei laufender Musik kommt von den bewegten Balken, die mit jedem Bild neu gezeichnet werden.

## Dienste und Danke

- Wetter: [Open-Meteo](https://open-meteo.com) (CC BY 4.0). Songtexte: [LRCLIB](https://lrclib.net).
  Beide werden erst gefragt, wenn du die Seite öffnest; dabei werden der eingestellte Ort
  bzw. Titel und Interpret übertragen.
- Gestaltung nach „Dynamic Island for Windows" von devcode90 (MIT).
- Oberfläche mit [Slint](https://slint.dev) (Slint Royalty-free License).

Lizenz: [MIT](LICENSE)
