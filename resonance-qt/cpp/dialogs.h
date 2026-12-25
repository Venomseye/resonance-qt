// Shared look and small building blocks for every dialog.
#pragma once
#include "theme.h"

#include <QAbstractButton>
#include <QDialog>
#include <QFrame>
#include <QHBoxLayout>
#include <QLabel>
#include <QLineEdit>
#include <QPainter>
#include <QProxyStyle>
#include <QPushButton>
#include <QVBoxLayout>

// Dialog buttons without the old system-theme icons.
class PlainStyle : public QProxyStyle {
public:
    using QProxyStyle::QProxyStyle;
    int styleHint(StyleHint h, const QStyleOption *o, const QWidget *w, QStyleHintReturn *r) const override {
        return h == SH_DialogButtonBox_ButtonsHaveIcons ? 0 : QProxyStyle::styleHint(h, o, w, r);
    }
};

/// On/off switch.
class Switch : public QAbstractButton {
public:
    Switch(bool on, QWidget *parent) : QAbstractButton(parent) {
        setCheckable(true);
        setChecked(on);
        setCursor(Qt::PointingHandCursor);
        setFixedSize(46, 26);
    }

protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing);
        p.setPen(hasFocus() ? QPen(Theme::fg(0.8), 1.5) : QPen(Qt::NoPen));
        p.setBrush(isChecked() ? Theme::i().accent() : Theme::fg(0.18));
        p.drawRoundedRect(QRectF(rect()).adjusted(1, 1, -1, -1), 12, 12);
        p.setPen(Qt::NoPen);
        p.setBrush(Qt::white);
        p.drawEllipse(QRectF(isChecked() ? 23 : 3, 3, 20, 20));
    }
};

namespace Ui {

inline QVBoxLayout *page(QDialog &d, const QString &title) {
    d.setWindowTitle(title);
    d.setStyleSheet(QStringLiteral(
        "QLabel#heading { font-size: 20px; font-weight: 800; }"
        "QLabel#section { font-size: 12px; font-weight: 700; color: %1; }"
        "QFrame#card { background: rgba(255,255,255,0.05); border-radius: 14px; }"
        "QLineEdit#field { padding: 10px 12px; border-radius: 10px; background: rgba(255,255,255,0.07); border: 1px solid transparent; }"
        "QLineEdit#field:focus { border: 1px solid %2; }"
        "QLabel#key { background: rgba(255,255,255,0.09); border-radius: 6px; padding: 3px 8px; font-weight: 700; font-size: 12px; }"
        "QPushButton#segment:checked { background: %2; color: white; }"
        "QPushButton#danger { background: #c0394b; color: white; }"
        "QPushButton#danger:hover { background: #d4485b; }")
                        .arg(Theme::dim().name(), Theme::i().accent().name()));
    auto *v = new QVBoxLayout(&d);
    v->setContentsMargins(24, 22, 24, 20);
    v->setSpacing(12);
    auto *h = new QLabel(title, &d);
    h->setObjectName("heading");
    v->addWidget(h);
    return v;
}

/// A titled, rounded group of rows.
inline QVBoxLayout *card(QVBoxLayout *v, const QString &title) {
    auto *label = new QLabel(title.toUpper());
    label->setObjectName("section");
    auto *frame = new QFrame;
    frame->setObjectName("card");
    auto *rows = new QVBoxLayout(frame);
    rows->setContentsMargins(16, 12, 16, 12);
    rows->setSpacing(14);
    v->addSpacing(2);
    v->addWidget(label);
    v->addWidget(frame);
    return rows;
}

/// Title and description on the left, a control on the right.
inline void row(QVBoxLayout *card, const QString &title, const QString &hint, QWidget *control) {
    auto *h = new QHBoxLayout;
    h->setSpacing(24);
    auto *text = new QVBoxLayout;
    text->setSpacing(1);
    text->addWidget(new QLabel(title));
    auto *sub = new QLabel(hint);
    sub->setObjectName("dim");
    sub->setStyleSheet(QStringLiteral("font-size: 12px;"));
    text->addWidget(sub);
    h->addLayout(text, 1);
    h->addWidget(control, 0, Qt::AlignVCenter);
    card->addLayout(h);
}

/// Right-aligned buttons; returns the main one.
inline QPushButton *footer(QDialog &d, QVBoxLayout *v, const QString &action, bool cancel, bool danger = false) {
    auto *h = new QHBoxLayout;
    h->addStretch();
    if (cancel) {
        auto *no = new QPushButton(QObject::tr("Cancel"), &d);
        no->setAutoDefault(false);
        QObject::connect(no, &QPushButton::clicked, &d, &QDialog::reject);
        h->addWidget(no);
    }
    auto *yes = new QPushButton(action, &d);
    yes->setObjectName(danger ? "danger" : "accent");
    yes->setDefault(true);
    QObject::connect(yes, &QPushButton::clicked, &d, &QDialog::accept);
    h->addWidget(yes);
    v->addSpacing(4);
    v->addLayout(h);
    return yes;
}

inline bool confirm(QWidget *parent, const QString &title, const QString &text, const QString &action, bool danger) {
    QDialog d(parent);
    d.setMinimumWidth(360);
    QVBoxLayout *v = page(d, title);
    auto *body = new QLabel(text, &d);
    body->setTextFormat(Qt::PlainText);
    body->setWordWrap(true);
    v->addWidget(body);
    footer(d, v, action, true, danger);
    return d.exec() == QDialog::Accepted;
}

/// Asks for a name; returns it trimmed, or an empty string if cancelled.
inline QString prompt(QWidget *parent, const QString &title, const QString &initial, const QString &action) {
    QDialog d(parent);
    d.setMinimumWidth(360);
    QVBoxLayout *v = page(d, title);
    auto *edit = new QLineEdit(initial, &d);
    edit->setObjectName("field");
    edit->setPlaceholderText(QObject::tr("Playlist name"));
    v->addWidget(edit);
    QPushButton *ok = footer(d, v, action, true);
    ok->setEnabled(!initial.trimmed().isEmpty());
    QObject::connect(edit, &QLineEdit::textChanged, ok, [ok](const QString &t) { ok->setEnabled(!t.trimmed().isEmpty()); });
    edit->selectAll();
    edit->setFocus();
    return d.exec() == QDialog::Accepted ? edit->text().trimmed() : QString();
}

} // namespace Ui
