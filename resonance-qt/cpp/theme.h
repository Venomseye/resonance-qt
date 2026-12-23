// Colors, icons and the application stylesheet. The accent follows the cover
// of the playing song, like the GTK version.
#pragma once
#include <QColor>
#include <QIcon>
#include <QList>
#include <QObject>
#include <QPixmap>
#include <QString>

class Theme : public QObject {
    Q_OBJECT
public:
    static Theme &i();

    // Fixed palette (dark only), taken from the GTK stylesheet.
    static QColor window() { return QColor(0x12, 0x12, 0x16); }
    static QColor bar() { return QColor(0x18, 0x18, 0x1f); }
    static QColor popup() { return QColor(0x1f, 0x1f, 0x27); }
    static QColor fg() { return QColor(0xf4, 0xf4, 0xf8); }
    static QColor fg(qreal alpha) {
        QColor c = fg();
        c.setAlphaF(alpha);
        return c;
    }
    /// Secondary text: never fainter than 74 % white.
    static QColor dim() { return fg(0.74); }

    QColor accent() const { return m_accent; }
    QColor accentText() const { return m_accentText; }
    QColor accentAlpha(qreal a) const {
        QColor c = m_accent;
        c.setAlphaF(a);
        return c;
    }
    const QList<QColor> &glow() const { return m_glow; }

    /// `glowCsv` is "#rrggbb,#rrggbb,...".
    void setAccent(const QString &accent, const QString &text, const QString &glowCsv);
    QString styleSheet() const;

signals:
    void changed();

private:
    Theme();
    QColor m_accent, m_accentText;
    QList<QColor> m_glow;
};

namespace Icons {
/// Symbolic SVG from the bundled set, tinted with `color`.
QPixmap pixmap(const QString &name, const QColor &color, int size, qreal dpr = 1.0);
QIcon icon(const QString &name, const QColor &color, int size);
/// Fallback glyph painted when an icon is missing (never silently blank).
}
