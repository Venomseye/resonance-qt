#include "widgets.h"

#include "theme.h"

#include <QGraphicsOpacityEffect>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPropertyAnimation>
#include <QTimer>
#include <QWheelEvent>

// ---------------------------------------------------------------- IconButton

IconButton::IconButton(const QString &icon, int iconSize, int box, Kind kind, QWidget *parent)
    : QAbstractButton(parent), m_icon(icon), m_size(iconSize), m_box(box), m_kind(kind) {
    setFixedSize(box, box);
    setCursor(Qt::PointingHandCursor);
    setFocusPolicy(Qt::TabFocus);
    if (kind == Toggle) setCheckable(true);
    connect(&Theme::i(), &Theme::changed, this, qOverload<>(&QWidget::update));
}

void IconButton::setIconName(const QString &icon) {
    if (icon == m_icon) return;
    m_icon = icon;
    update();
}

void IconButton::paintEvent(QPaintEvent *) {
    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing);
    const Theme &t = Theme::i();
    const bool hover = underMouse() && isEnabled();
    const QRectF r = QRectF(rect()).adjusted(1, 1, -1, -1);
    QColor iconColor = Theme::fg(0.88);
    if (m_kind == Play) {
        QColor bg = t.accent();
        if (hover) bg = bg.lighter(110);
        if (isDown()) bg = bg.darker(108);
        p.setPen(Qt::NoPen);
        p.setBrush(bg);
        const qreal s = isDown() ? 0.97 : (hover ? 1.0 : 0.96);
        p.drawEllipse(r.center(), r.width() / 2 * s, r.height() / 2 * s);
        iconColor = Qt::white;
    } else {
        QColor bg = Qt::transparent;
        if (isChecked()) {
            bg = t.accentAlpha(0.22);
            iconColor = t.accentText();
        } else if (m_kind == Toggle) {
            iconColor = Theme::fg(0.62);
        }
        if (hover) bg = isChecked() ? t.accentAlpha(0.32) : Theme::fg(0.09);
        if (isDown()) bg = Theme::fg(0.14);
        p.setPen(Qt::NoPen);
        p.setBrush(bg);
        p.drawEllipse(r);
        if (hover && !isChecked()) iconColor = Theme::fg();
    }
    if (!isEnabled()) iconColor.setAlphaF(0.35);
    if (hasFocus() && !isDown() && focusPolicy() != Qt::NoFocus) {
        p.setBrush(Qt::NoBrush);
        p.setPen(QPen(t.accentText(), 2));
        p.drawEllipse(r.adjusted(1, 1, -1, -1));
    }
    const qreal dpr = devicePixelRatioF();
    const QPixmap pm = Icons::pixmap(m_icon, iconColor, m_size, dpr);
    p.drawPixmap(QPointF((width() - m_size) / 2.0, (height() - m_size) / 2.0), pm);
}

// -------------------------------------------------------------------- Slider

Slider::Slider(QWidget *parent) : QWidget(parent) {
    setFixedHeight(22);
    setCursor(Qt::PointingHandCursor);
    setFocusPolicy(Qt::TabFocus);
    setMouseTracking(true);
    m_grow.setDuration(140);
    m_grow.setStartValue(0.0);
    m_grow.setEndValue(1.0);
    connect(&m_grow, &QVariantAnimation::valueChanged, this, qOverload<>(&QWidget::update));
    connect(&Theme::i(), &Theme::changed, this, qOverload<>(&QWidget::update));
}

void Slider::setRange(qint64 min, qint64 max) {
    m_min = min;
    m_max = qMax(min + 1, max);
    m_value = qBound(m_min, m_value, m_max);
    update();
}

void Slider::setValue(qint64 v) {
    if (m_drag) return;
    v = qBound(m_min, v, m_max);
    if (v == m_value) return;
    m_value = v;
    update();
}

QRectF Slider::track() const { return QRectF(8, 0, width() - 16, height()); }

qint64 Slider::valueAt(qreal x) const {
    const QRectF t = track();
    const qreal f = qBound(0.0, (x - t.left()) / t.width(), 1.0);
    return m_min + qRound64(f * (m_max - m_min));
}

void Slider::paintEvent(QPaintEvent *) {
    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing);
    const qreal grow = m_grow.currentValue().toReal();
    const qreal h = 6 + 4 * grow;
    const QRectF t = track();
    const QRectF bar(t.left(), (height() - h) / 2, t.width(), h);
    p.setPen(Qt::NoPen);
    p.setBrush(Theme::fg(0.18));
    p.drawRoundedRect(bar, h / 2, h / 2);
    const qreal f = qreal(m_value - m_min) / qreal(m_max - m_min);
    QRectF fill = bar;
    fill.setWidth(qMax(h, bar.width() * f));
    if (f <= 0.0) fill.setWidth(0);
    p.setBrush(m_accent ? Theme::i().accent() : Theme::fg(0.85));
    if (fill.width() > 0) p.drawRoundedRect(fill, h / 2, h / 2);
    if (grow > 0.01 || hasFocus()) {
        const qreal k = hasFocus() ? 1.0 : grow;
        p.setBrush(QColor(255, 255, 255, int(255 * k)));
        p.drawEllipse(QPointF(bar.left() + bar.width() * f, height() / 2.0), 8 * k, 8 * k);
    }
}

void Slider::mousePressEvent(QMouseEvent *e) {
    if (e->button() != Qt::LeftButton) return;
    m_drag = true;
    m_value = valueAt(e->position().x());
    m_grow.setDirection(QAbstractAnimation::Forward);
    if (m_grow.state() != QAbstractAnimation::Running) m_grow.start();
    update();
    emit moved(m_value);
}

void Slider::mouseMoveEvent(QMouseEvent *e) {
    if (!m_drag) return;
    m_value = valueAt(e->position().x());
    update();
    emit moved(m_value);
}

void Slider::mouseReleaseEvent(QMouseEvent *e) {
    if (e->button() != Qt::LeftButton || !m_drag) return;
    m_drag = false;
    m_value = valueAt(e->position().x());
    update();
    emit released(m_value);
    if (!underMouse()) {
        m_grow.setDirection(QAbstractAnimation::Backward);
        m_grow.start();
    }
}

void Slider::enterEvent(QEnterEvent *) {
    m_hover = true;
    m_grow.setDirection(QAbstractAnimation::Forward);
    m_grow.start();
}

void Slider::leaveEvent(QEvent *) {
    m_hover = false;
    if (m_drag) return;
    m_grow.setDirection(QAbstractAnimation::Backward);
    m_grow.start();
}

void Slider::wheelEvent(QWheelEvent *e) {
    const qint64 step = qMax<qint64>(1, (m_max - m_min) / 50);
    m_value = qBound(m_min, m_value + (e->angleDelta().y() > 0 ? step : -step), m_max);
    update();
    emit moved(m_value);
    emit released(m_value);
    e->accept();
}

void Slider::keyPressEvent(QKeyEvent *e) {
    const qint64 step = qMax<qint64>(1, (m_max - m_min) / 50);
    if (e->key() == Qt::Key_Left || e->key() == Qt::Key_Right) {
        m_value = qBound(m_min, m_value + (e->key() == Qt::Key_Right ? step : -step), m_max);
        update();
        emit moved(m_value);
        emit released(m_value);
    } else {
        QWidget::keyPressEvent(e);
    }
}

// ------------------------------------------------------------------ PillTabs

PillTabs::PillTabs(QWidget *parent) : QWidget(parent) {
    setCursor(Qt::PointingHandCursor);
    setMouseTracking(true);
    setFocusPolicy(Qt::TabFocus);
    m_anim.setDuration(220);
    m_anim.setEasingCurve(QEasingCurve::OutCubic);
    connect(&m_anim, &QVariantAnimation::valueChanged, this, [this](const QVariant &v) {
        m_pos = v.toReal();
        update();
    });
    connect(&Theme::i(), &Theme::changed, this, qOverload<>(&QWidget::update));
}

int PillTabs::addTab(const QString &text, const QString &icon) {
    m_tabs.append({text, icon});
    updateGeometry();
    return m_tabs.size() - 1;
}

QSize PillTabs::sizeHint() const { return QSize(m_tabs.size() * 112 + 8, 44); }

QRectF PillTabs::tabRect(int i) const {
    const qreal w = (width() - 8.0) / qMax(1, int(m_tabs.size()));
    return QRectF(4 + w * i, 4, w, height() - 8);
}

void PillTabs::setCurrent(int i) {
    if (i < 0 || i >= m_tabs.size() || i == m_current) return;
    m_anim.stop();
    m_anim.setStartValue(m_pos);
    m_anim.setEndValue(qreal(i));
    m_anim.start();
    m_current = i;
    update();
    emit currentChanged(i);
}

void PillTabs::paintEvent(QPaintEvent *) {
    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing);
    const Theme &t = Theme::i();
    p.setPen(Qt::NoPen);
    p.setBrush(Theme::fg(0.07));
    p.drawRoundedRect(rect(), height() / 2.0, height() / 2.0);

    if (m_hover >= 0 && m_hover != m_current) {
        p.setBrush(Theme::fg(0.08));
        const QRectF r = tabRect(m_hover);
        p.drawRoundedRect(r, r.height() / 2, r.height() / 2);
    }
    QRectF a = tabRect(0);
    a.moveLeft(tabRect(0).left() + m_pos * a.width());
    p.setBrush(t.accent());
    p.drawRoundedRect(a, a.height() / 2, a.height() / 2);

    QFont f = font();
    f.setBold(true);
    p.setFont(f);
    const QFontMetrics fm(f);
    const qreal dpr = devicePixelRatioF();
    for (int i = 0; i < m_tabs.size(); ++i) {
        const QRectF r = tabRect(i);
        const bool on = i == m_current;
        const QColor c = on ? QColor(Qt::white) : (i == m_hover ? Theme::fg() : Theme::fg(0.78));
        const int iconSize = 16, gap = 7;
        const int textW = fm.horizontalAdvance(m_tabs[i].text);
        const qreal total = iconSize + gap + textW;
        const qreal x = r.center().x() - total / 2;
        p.drawPixmap(QPointF(x, r.center().y() - iconSize / 2.0), Icons::pixmap(m_tabs[i].icon, c, iconSize, dpr));
        p.setPen(c);
        p.drawText(QRectF(x + iconSize + gap, r.top(), textW + 4, r.height()), Qt::AlignVCenter | Qt::AlignLeft, m_tabs[i].text);
        p.setPen(Qt::NoPen);
    }
    if (m_kbFocus && hasFocus()) {
        p.setBrush(Qt::NoBrush);
        p.setPen(QPen(t.accentText(), 2));
        p.drawRoundedRect(QRectF(rect()).adjusted(1, 1, -1, -1), height() / 2.0, height() / 2.0);
    }
}

void PillTabs::mousePressEvent(QMouseEvent *e) {
    for (int i = 0; i < m_tabs.size(); ++i)
        if (tabRect(i).contains(e->position())) setCurrent(i);
}

void PillTabs::mouseMoveEvent(QMouseEvent *e) {
    int h = -1;
    for (int i = 0; i < m_tabs.size(); ++i)
        if (tabRect(i).contains(e->position())) h = i;
    if (h != m_hover) {
        m_hover = h;
        update();
    }
}

void PillTabs::leaveEvent(QEvent *) {
    m_hover = -1;
    update();
}

void PillTabs::focusInEvent(QFocusEvent *e) {
    m_kbFocus = e->reason() == Qt::TabFocusReason || e->reason() == Qt::BacktabFocusReason;
    QWidget::focusInEvent(e);
    update();
}

void PillTabs::keyPressEvent(QKeyEvent *e) {
    if (e->key() == Qt::Key_Left) setCurrent(m_current - 1);
    else if (e->key() == Qt::Key_Right) setCurrent(m_current + 1);
    else QWidget::keyPressEvent(e);
}

// --------------------------------------------------------------------- Toast

Toast::Toast(QWidget *parent) : QLabel(parent), m_timer(new QTimer(this)) {
    setAttribute(Qt::WA_TransparentForMouseEvents);
    setAlignment(Qt::AlignCenter);
    setStyleSheet("background: rgba(36,36,46,240); color: #f4f4f8; border-radius: 18px; padding: 9px 20px; font-weight: 600;");
    auto *fx = new QGraphicsOpacityEffect(this);
    fx->setOpacity(1.0);
    setGraphicsEffect(fx);
    hide();
    m_timer->setSingleShot(true);
    connect(m_timer, &QTimer::timeout, this, [this, fx] {
        auto *a = new QPropertyAnimation(fx, "opacity", this);
        a->setDuration(300);
        a->setStartValue(1.0);
        a->setEndValue(0.0);
        connect(a, &QPropertyAnimation::finished, this, [this] { hide(); });
        a->start(QAbstractAnimation::DeleteWhenStopped);
    });
}

void Toast::show(const QString &text) {
    setText(text);
    adjustSize();
    if (auto *fx = qobject_cast<QGraphicsOpacityEffect *>(graphicsEffect())) fx->setOpacity(1.0);
    place();
    raise();
    QLabel::show();
    m_timer->start(2600);
}

void Toast::place() {
    if (!parentWidget()) return;
    move((parentWidget()->width() - width()) / 2, parentWidget()->height() - height() - 120);
}
