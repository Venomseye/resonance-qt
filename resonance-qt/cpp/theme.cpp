#include "theme.h"

#include <QCache>
#include <QPainter>
#include <QStringList>

Theme &Theme::i() {
    static Theme t;
    return t;
}

Theme::Theme() {
    m_accent = QColor(0x7c, 0x6c, 0xf5);
    m_accentText = QColor(0xb7, 0xae, 0xfa);
    m_glow = {QColor(0x59, 0x4b, 0xc9)};
}

void Theme::setAccent(const QString &accent, const QString &text, const QString &glowCsv) {
    QColor a(accent), t(text);
    QList<QColor> g;
    for (const QString &s : glowCsv.split(',', Qt::SkipEmptyParts)) {
        QColor c(s);
        if (c.isValid()) g.append(c);
    }
    if (g.isEmpty()) g.append(a);
    if (!a.isValid() || !t.isValid()) return;
    const bool same = a == m_accent && t == m_accentText && g == m_glow;
    m_accent = a;
    m_accentText = t;
    m_glow = g;
    if (!same) emit changed();
}

static QString rgba(const QColor &c) {
    return QStringLiteral("rgba(%1,%2,%3,%4)").arg(c.red()).arg(c.green()).arg(c.blue()).arg(c.alphaF(), 0, 'f', 3);
}

QString Theme::styleSheet() const {
    const QString fgc = fg().name(), dimc = rgba(dim());
    return QStringLiteral(R"(
QWidget { color: %1; font-size: 14px; }
QMainWindow, QDialog { background: #121216; }
QToolTip { background: rgba(0,0,0,224); color: white; border: none; border-radius: 8px; padding: 4px 9px; font-weight: 600; }
QLineEdit#search { min-height: 40px; padding: 0 16px; border-radius: 20px; background: %2; border: 1px solid %3; selection-background-color: %4; }
QLineEdit#search:focus { background: %5; border: 2px solid %4; padding: 0 15px; }
QLabel#dim { color: %6; }
QLabel#sectionTitle { font-size: 18px; font-weight: 800; }
QLabel#npTitle { font-size: 23px; font-weight: 800; }
QLabel#npArtist { font-size: 16px; }
QLabel#barTitle { font-weight: 700; font-size: 15px; }
QLabel#barArtist { color: %6; }
QLabel#timeLabel { color: %6; font-size: 12px; }
QPushButton { background: %2; border: none; border-radius: 16px; padding: 7px 18px; font-weight: 600; }
QPushButton:hover { background: %5; }
QPushButton:pressed { background: %3; }
QPushButton:focus { border: 2px solid %4; padding: 5px 16px; }
QPushButton#accent { background: %4; color: white; }
QPushButton#accent:hover { background: %7; }
QPushButton:checked { background: %8; color: %9; }
QMenu { background: #1c1c23; border: 1px solid %3; border-radius: 14px; padding: 8px; }
QMenu::item { padding: 9px 30px 9px 14px; border-radius: 9px; min-width: 170px; }
QMenu::item:selected { background: %8; color: white; }
QMenu::item:disabled { color: %6; background: transparent; }
QMenu::icon { padding-left: 10px; }
QMenu::separator { height: 1px; background: %2; margin: 6px 10px; }
QMenu::indicator { width: 14px; height: 14px; margin-left: 4px; }
QScrollBar:vertical { background: transparent; width: 12px; margin: 2px; }
QScrollBar::handle:vertical { background: %3; border-radius: 4px; min-height: 36px; margin: 0 2px; }
QScrollBar::handle:vertical:hover { background: %10; }
QScrollBar::add-line, QScrollBar::sub-line, QScrollBar::add-page, QScrollBar::sub-page { background: none; height: 0; }
QListView { background: transparent; border: none; outline: none; }
QTableWidget { background: transparent; border: none; gridline-color: transparent; }
QCheckBox { spacing: 8px; }
QInputDialog QLineEdit, QComboBox { padding: 7px 10px; border-radius: 8px; background: %2; border: 1px solid %3; }
QListWidget { background: #17171d; border: 1px solid %2; border-radius: 12px; padding: 6px; outline: none; }
QListWidget::item { padding: 8px 10px; border-radius: 8px; }
QListWidget::item:selected { background: %8; color: white; }
QPushButton:disabled { color: %6; }
)")
        .arg(fgc, rgba(fg(0.09)), rgba(fg(0.12)), m_accent.name(), rgba(fg(0.13)), dimc, m_accent.lighter(112).name(),
             rgba(accentAlpha(0.28)), m_accentText.name(), rgba(fg(0.22)));
}

namespace Icons {

QPixmap pixmap(const QString &name, const QColor &color, int size, qreal dpr) {
    static QCache<QString, QPixmap> cache(256);
    const QString key = QStringLiteral("%1|%2|%3|%4").arg(name).arg(color.rgba(), 8, 16).arg(size).arg(dpr);
    if (QPixmap *hit = cache.object(key)) return *hit;

    const int px = qRound(size * dpr);
    QPixmap base = QIcon(QStringLiteral(":/icons/%1.svg").arg(name)).pixmap(QSize(px, px));
    QPixmap out(px, px);
    out.fill(Qt::transparent);
    QPainter p(&out);
    p.setRenderHint(QPainter::Antialiasing);
    if (base.isNull()) {
        // Missing icon: draw a visible placeholder instead of nothing.
        qWarning("resonance-qt: icon '%s' could not be loaded", qPrintable(name));
        p.setPen(QPen(color, qMax(1.0, px / 12.0)));
        p.drawRoundedRect(QRectF(px * 0.2, px * 0.2, px * 0.6, px * 0.6), px * 0.1, px * 0.1);
    } else {
        p.drawPixmap(0, 0, base.scaled(px, px, Qt::KeepAspectRatio, Qt::SmoothTransformation));
        p.setCompositionMode(QPainter::CompositionMode_SourceIn);
        p.fillRect(out.rect(), color);
    }
    p.end();
    out.setDevicePixelRatio(dpr);
    cache.insert(key, new QPixmap(out));
    return out;
}

QIcon icon(const QString &name, const QColor &color, int size) { return QIcon(pixmap(name, color, size, 2.0)); }

} // namespace Icons
