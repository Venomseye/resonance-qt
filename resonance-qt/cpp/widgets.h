// Small custom-painted controls: icon buttons, the seek/volume slider, the
// pill tab switcher and the toast notification.
#pragma once
#include <QAbstractButton>
#include <QLabel>
#include <QVariantAnimation>
#include <QWidget>

class IconButton : public QAbstractButton {
    Q_OBJECT
public:
    enum Kind { Plain, Play, Toggle };
    IconButton(const QString &icon, int iconSize, int box, Kind kind = Plain, QWidget *parent = nullptr);
    void setIconName(const QString &icon);
    QString iconName() const { return m_icon; }
    QSize sizeHint() const override { return QSize(m_box, m_box); }

protected:
    void paintEvent(QPaintEvent *) override;
    void enterEvent(QEnterEvent *) override { update(); }
    void leaveEvent(QEvent *) override { update(); }
    void focusInEvent(QFocusEvent *e) override { QAbstractButton::focusInEvent(e); update(); }
    void focusOutEvent(QFocusEvent *e) override { QAbstractButton::focusOutEvent(e); update(); }

private:
    QString m_icon;
    int m_size, m_box;
    Kind m_kind;
};

/// Horizontal slider drawn as a pill; the knob appears on hover.
class Slider : public QWidget {
    Q_OBJECT
public:
    explicit Slider(QWidget *parent = nullptr);
    void setRange(qint64 min, qint64 max);
    void setValue(qint64 v); // ignored while the user drags
    qint64 value() const { return m_value; }
    bool dragging() const { return m_drag; }
    void setAccentFill(bool on) { m_accent = on; update(); }
    QSize sizeHint() const override { return QSize(120, 22); }

signals:
    /// Emitted while dragging and on click.
    void moved(qint64 value);
    void released(qint64 value);

protected:
    void paintEvent(QPaintEvent *) override;
    void mousePressEvent(QMouseEvent *) override;
    void mouseMoveEvent(QMouseEvent *) override;
    void mouseReleaseEvent(QMouseEvent *) override;
    void enterEvent(QEnterEvent *) override;
    void leaveEvent(QEvent *) override;
    void wheelEvent(QWheelEvent *) override;
    void keyPressEvent(QKeyEvent *) override;

private:
    qint64 valueAt(qreal x) const;
    QRectF track() const;
    qint64 m_min = 0, m_max = 1, m_value = 0;
    bool m_drag = false, m_hover = false, m_accent = true;
    QVariantAnimation m_grow;
};

/// Rounded tab switcher with an animated highlight.
class PillTabs : public QWidget {
    Q_OBJECT
public:
    struct Tab {
        QString text, icon;
    };
    explicit PillTabs(QWidget *parent = nullptr);
    int addTab(const QString &text, const QString &icon);
    void setCurrent(int i);
    int current() const { return m_current; }
    QSize sizeHint() const override;

signals:
    void currentChanged(int index);

protected:
    void paintEvent(QPaintEvent *) override;
    void mousePressEvent(QMouseEvent *) override;
    void mouseMoveEvent(QMouseEvent *) override;
    void leaveEvent(QEvent *) override;
    void keyPressEvent(QKeyEvent *) override;
    void focusInEvent(QFocusEvent *) override;
    void focusOutEvent(QFocusEvent *e) override { QWidget::focusOutEvent(e); update(); }

private:
    bool m_kbFocus = false;
    QRectF tabRect(int i) const;
    QList<Tab> m_tabs;
    int m_current = 0, m_hover = -1;
    qreal m_pos = 0; // animated tab position
    QVariantAnimation m_anim;
};

/// Short message that fades out at the bottom of its parent.
class Toast : public QLabel {
    Q_OBJECT
public:
    explicit Toast(QWidget *parent);
    void show(const QString &text);

private:
    void place();
    QTimer *m_timer;
};
