// Entry point of the Qt frontend: called from Rust's `main`.
#include "covers.h"
#include "dialogs.h"
#include "mainwindow.h"
#include "theme.h"

#include <QApplication>
#include <QFont>
#include <QIcon>
#include <QLabel>
#include <QMessageBox>
#include <QPalette>
#include <QStyleFactory>
#include <QTimer>
#include "resonance-qt/src/bridge.cxxqt.h"

static void applyDarkPalette(QApplication &app) {
    app.setStyle(new PlainStyle(QStyleFactory::create(QStringLiteral("Fusion"))));
    QPalette p;
    const QColor bg = Theme::window(), fg = Theme::fg();
    p.setColor(QPalette::Window, bg);
    p.setColor(QPalette::WindowText, fg);
    p.setColor(QPalette::Base, QColor(0x1a, 0x1a, 0x21));
    p.setColor(QPalette::AlternateBase, bg);
    p.setColor(QPalette::Text, fg);
    p.setColor(QPalette::Button, QColor(0x24, 0x24, 0x2c));
    p.setColor(QPalette::ButtonText, fg);
    p.setColor(QPalette::ToolTipBase, QColor(0, 0, 0));
    p.setColor(QPalette::ToolTipText, Qt::white);
    p.setColor(QPalette::PlaceholderText, Theme::fg(0.55));
    p.setColor(QPalette::Highlight, Theme::i().accent());
    p.setColor(QPalette::HighlightedText, Qt::white);
    p.setColor(QPalette::Disabled, QPalette::Text, Theme::fg(0.4));
    p.setColor(QPalette::Disabled, QPalette::ButtonText, Theme::fg(0.4));
    app.setPalette(p);
}

extern "C" int resonance_run(int argc, char **argv) {
    QApplication app(argc, argv);
    QApplication::setApplicationName(QStringLiteral("resonance"));
    QApplication::setApplicationDisplayName(QStringLiteral("Resonance"));
    QApplication::setDesktopFileName(QStringLiteral("dev.resonance.Player.Qt"));
    QApplication::setWindowIcon(QIcon(QStringLiteral(":/icons/dev.resonance.Player.svg")));
    applyDarkPalette(app);
    // Name CJK fallbacks so Japanese, Korean and Chinese text has a known font.
    QFont font = app.font();
    QStringList families = font.families();
    if (families.isEmpty()) families << font.family();
    families << QStringLiteral("Noto Sans CJK JP") << QStringLiteral("Noto Sans CJK KR")
             << QStringLiteral("Noto Sans CJK SC");
    font.setFamilies(families);
    app.setFont(font);
    app.setStyleSheet(Theme::i().styleSheet());

    Backend backend;
    const QString err = backend.start();
    if (!err.isEmpty()) {
        QMessageBox::critical(nullptr, QStringLiteral("Resonance"),
                              QStringLiteral("Audio engine unavailable.\n\n%1").arg(err));
        return 1;
    }

    MainWindow window(&backend);
    window.show();
    QStringList paths = app.arguments().mid(1);
    paths.removeIf([](const QString &a) { return a.startsWith(QLatin1Char('-')); });
    if (!paths.isEmpty()) window.openPaths(paths);
    // Developer hook: RES_QT_SHOT=file.png [RES_QT_PAGE=n] [RES_QT_PLAY=1] saves a screenshot and exits.
    if (qEnvironmentVariableIsSet("RES_QT_SHOT")) {
        const QString file = qEnvironmentVariable("RES_QT_SHOT");
        window.resize(1100, 720);
        QTimer::singleShot(500, &window, [&window, &backend] {
            window.showPage(qEnvironmentVariableIntValue("RES_QT_PAGE"));
            if (qEnvironmentVariableIsSet("RES_QT_PLAY")) backend.play_song(qEnvironmentVariableIntValue("RES_QT_PLAY") - 1);
        });
        QTimer::singleShot(qEnvironmentVariableIntValue("RES_QT_WAIT") > 0 ? qEnvironmentVariableIntValue("RES_QT_WAIT") : 2500, &window, [&window, &app, file] {
            const bool ok = window.grab().save(file);
            if (!ok) qWarning("screenshot failed: %s", qPrintable(file));
            app.quit();
        });
    }
    const int code = app.exec();
    CoverCache::i().clear();
    return code;
}
