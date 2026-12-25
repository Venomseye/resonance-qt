#include "playerbar.h"

#include "covers.h"
#include "theme.h"
#include "widgets.h"

#include <QHBoxLayout>
#include <QMouseEvent>
#include <QPainter>
#include <QVBoxLayout>
#include "resonance-qt/src/bridge.cxxqt.h"

// ------------------------------------------------------------- ElidedLabel

void ElidedLabel::setFullText(const QString &s) {
    m_full = s;
    setText(fontMetrics().elidedText(s, Qt::ElideRight, width()));
    setToolTip(s);
}

void ElidedLabel::resizeEvent(QResizeEvent *e) {
    QLabel::resizeEvent(e);
    setText(fontMetrics().elidedText(m_full, Qt::ElideRight, width()));
}

// ------------------------------------------------------------- BadgeButton

BadgeButton::BadgeButton(QWidget *parent) : QWidget(parent) {
    setCursor(Qt::PointingHandCursor);
    setToolTip(tr("Audio Info"));
    connect(&Theme::i(), &Theme::changed, this, qOverload<>(&QWidget::update));
}

void BadgeButton::setBadge(const QString &text, bool hires) {
    m_text = text;
    m_hires = hires;
    setVisible(!text.isEmpty());
    updateGeometry();
    update();
}

QSize BadgeButton::sizeHint() const {
    QFont f = font();
    f.setPixelSize(11);
    f.setBold(true);
    return QSize(QFontMetrics(f).horizontalAdvance(m_text) + 22, 20);
}

void BadgeButton::paintEvent(QPaintEvent *) {
    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing);
    QColor bg = m_hires ? Theme::i().accentAlpha(underMouse() ? 0.4 : 0.3) : Theme::fg(underMouse() ? 0.2 : 0.12);
    p.setPen(Qt::NoPen);
    p.setBrush(bg);
    p.drawRoundedRect(rect(), height() / 2.0, height() / 2.0);
    QFont f = font();
    f.setPixelSize(11);
    f.setBold(true);
    p.setFont(f);
    p.setPen(m_hires ? Theme::i().accentText() : Theme::fg(0.9));
    p.drawText(rect(), Qt::AlignCenter, m_text);
}

void BadgeButton::mouseReleaseEvent(QMouseEvent *e) {
    if (e->button() == Qt::LeftButton && rect().contains(e->pos())) emit clicked();
}

// --------------------------------------------------------------- PlayerBar

PlayerBar::PlayerBar(Backend *b, QWidget *parent) : QWidget(parent), m_b(b) {
    setFixedHeight(96);
    setAttribute(Qt::WA_StyledBackground, false);

    m_cover = new QLabel(this);
    m_cover->setFixedSize(60, 60);
    m_title = new ElidedLabel(this);
    m_title->setObjectName("barTitle");
    m_artist = new ElidedLabel(this);
    m_artist->setObjectName("barArtist");
    m_badge = new BadgeButton(this);
    m_badge->hide();
    connect(m_badge, &BadgeButton::clicked, this, &PlayerBar::infoRequested);

    auto *texts = new QVBoxLayout;
    texts->setSpacing(1);
    texts->addStretch();
    texts->addWidget(m_title);
    texts->addWidget(m_artist);
    auto *badgeRow = new QHBoxLayout;
    badgeRow->addWidget(m_badge);
    badgeRow->addStretch();
    texts->addLayout(badgeRow);
    texts->addStretch();

    auto *left = new QHBoxLayout;
    left->setSpacing(14);
    left->addWidget(m_cover);
    left->addLayout(texts, 1);
    auto *leftBox = new QWidget(this);
    leftBox->setLayout(left);
    left->setContentsMargins(0, 0, 0, 0);
    leftBox->setMinimumWidth(240);
    leftBox->setMaximumWidth(380);

    // Transport + seek.
    m_shuffle = new IconButton(QStringLiteral("media-playlist-shuffle-symbolic"), 18, 38, IconButton::Toggle, this);
    m_prev = new IconButton(QStringLiteral("media-skip-backward-symbolic"), 20, 42, IconButton::Plain, this);
    m_play = new IconButton(QStringLiteral("media-playback-start-symbolic"), 26, 56, IconButton::Play, this);
    m_next = new IconButton(QStringLiteral("media-skip-forward-symbolic"), 20, 42, IconButton::Plain, this);
    m_repeat = new IconButton(QStringLiteral("media-playlist-repeat-symbolic"), 18, 38, IconButton::Toggle, this);
    m_shuffle->setToolTip(tr("Shuffle (Ctrl+S)"));
    m_prev->setToolTip(tr("Previous (Ctrl+←)"));
    m_play->setToolTip(tr("Play (Space)"));
    m_next->setToolTip(tr("Next (Ctrl+→)"));
    m_repeat->setToolTip(tr("Repeat: Off (Ctrl+R)"));
    auto *buttons = new QHBoxLayout;
    buttons->setSpacing(10);
    buttons->addStretch();
    for (QWidget *w : {static_cast<QWidget *>(m_shuffle), static_cast<QWidget *>(m_prev), static_cast<QWidget *>(m_play),
                       static_cast<QWidget *>(m_next), static_cast<QWidget *>(m_repeat)})
        buttons->addWidget(w);
    buttons->addStretch();

    m_elapsed = new QLabel(QStringLiteral("0:00"), this);
    m_elapsed->setObjectName("timeLabel");
    m_elapsed->setFixedWidth(40);
    m_elapsed->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    m_duration = new QLabel(QStringLiteral("0:00"), this);
    m_duration->setObjectName("timeLabel");
    m_duration->setFixedWidth(40);
    m_seek = new Slider(this);
    m_seek->setRange(0, 1);
    m_seek->setToolTip(tr("Seek"));
    auto *seekRow = new QHBoxLayout;
    seekRow->setSpacing(8);
    seekRow->addWidget(m_elapsed);
    seekRow->addWidget(m_seek, 1);
    seekRow->addWidget(m_duration);

    auto *center = new QVBoxLayout;
    center->setSpacing(0);
    center->setContentsMargins(0, 0, 0, 0);
    center->addLayout(buttons);
    center->addLayout(seekRow);

    // Right: info, volume.
    m_info = new IconButton(QStringLiteral("resonance-info-symbolic"), 18, 38, IconButton::Plain, this);
    m_info->setToolTip(tr("Audio Info"));
    m_mute = new IconButton(QStringLiteral("audio-volume-high-symbolic"), 18, 38, IconButton::Plain, this);
    m_volume = new Slider(this);
    m_volume->setRange(0, 1000);
    m_volume->setAccentFill(false);
    m_volume->setFixedWidth(110);
    m_volume->setToolTip(tr("Volume"));
    auto *right = new QHBoxLayout;
    right->setSpacing(4);
    right->addStretch();
    right->addWidget(m_info);
    right->addWidget(m_mute);
    right->addWidget(m_volume);
    auto *rightBox = new QWidget(this);
    rightBox->setLayout(right);
    right->setContentsMargins(0, 0, 0, 0);
    rightBox->setMinimumWidth(240);
    rightBox->setMaximumWidth(380);

    auto *row = new QHBoxLayout(this);
    row->setContentsMargins(28, 10, 28, 10);
    row->setSpacing(24);
    row->addWidget(leftBox, 1);
    row->addLayout(center, 2);
    row->addWidget(rightBox, 1);

    connect(m_play, &QAbstractButton::clicked, this, [this] { m_b->toggle_play(); });
    connect(m_prev, &QAbstractButton::clicked, this, [this] { m_b->previous(); });
    connect(m_next, &QAbstractButton::clicked, this, [this] { m_b->next(); });
    connect(m_shuffle, &QAbstractButton::clicked, this, [this] { m_b->toggle_shuffle(); });
    connect(m_repeat, &QAbstractButton::clicked, this, [this] { m_b->cycle_repeat(); });
    connect(m_info, &QAbstractButton::clicked, this, &PlayerBar::infoRequested);
    connect(m_mute, &QAbstractButton::clicked, this, [this] { m_b->toggle_mute(); });
    connect(m_volume, &Slider::moved, this, [this](qint64 v) { m_b->set_volume(v / 1000.0); });
    connect(m_seek, &Slider::moved, this, [this](qint64 v) { m_elapsed->setText(m_b->format_time(v)); });
    connect(m_seek, &Slider::released, this, [this](qint64 v) { m_b->seek(v); refreshAfterSeek(); tick(true); });

    m_timer.setInterval(40);
    m_timer.setTimerType(Qt::CoarseTimer);
    connect(&m_timer, &QTimer::timeout, this, [this] { tick(); });
    connect(&Theme::i(), &Theme::changed, this, [this] { applyCover(); update(); });
    connect(&CoverCache::i(), &CoverCache::updated, this, [this] { applyCover(); });

    refreshSettings();
    refreshTrack();
    refreshState();
}

void PlayerBar::paintEvent(QPaintEvent *) {
    QPainter p(this);
    p.fillRect(rect(), QColor(0x18, 0x18, 0x1f, 247));
    p.fillRect(QRect(0, 0, width(), 1), Theme::fg(0.07));
}

void PlayerBar::mouseReleaseEvent(QMouseEvent *e) {
    if (e->button() == Qt::LeftButton && m_cover->geometry().contains(e->pos())) emit trackClicked();
}

void PlayerBar::applyCover() {
    const qreal dpr = devicePixelRatioF();
    QPixmap pm = CoverCache::i().get(m_coverPath, 60, dpr);
    if (pm.isNull()) pm = CoverCache::i().placeholder(60, dpr);
    m_cover->setPixmap(pm);
}

void PlayerBar::refreshTrack() {
    const bool has = m_b->has_track();
    m_title->setFullText(has ? QString(m_b->now_title()) : tr("Nothing playing"));
    m_artist->setFullText(has ? QString(m_b->now_artist()) : QString());
    m_coverPath = m_b->now_path();
    applyCover();
    m_seek->setRange(0, qMax<qint64>(1, m_b->duration_ms()));
    m_lastSec = -1;
    tick(true);
    refreshBadge();
    m_prev->setEnabled(has);
    m_next->setEnabled(has);
}

void PlayerBar::refreshBadge() { m_badge->setBadge(m_b->now_badge(), m_b->now_is_hires()); }

void PlayerBar::refreshState() {
    const bool playing = m_b->is_playing();
    m_play->setIconName(playing ? QStringLiteral("media-playback-pause-symbolic") : QStringLiteral("media-playback-start-symbolic"));
    m_play->setToolTip(playing ? tr("Pause (Space)") : tr("Play (Space)"));
    m_shuffle->setChecked(m_b->shuffle());
    const int rep = m_b->repeat_mode();
    m_repeat->setChecked(rep != 0);
    m_repeat->setIconName(rep == 2 ? QStringLiteral("media-playlist-repeat-song-symbolic") : QStringLiteral("media-playlist-repeat-symbolic"));
    m_repeat->setToolTip(rep == 0 ? tr("Repeat: Off (Ctrl+R)") : rep == 1 ? tr("Repeat: All (Ctrl+R)") : tr("Repeat: One (Ctrl+R)"));
    m_seek->setRange(0, qMax<qint64>(1, m_b->duration_ms()));
    syncTimer();
    tick(true);
}

void PlayerBar::refreshSettings() {
    m_volume->setValue(qRound64(m_b->volume() * 1000));
    updateVolumeIcon();
}

void PlayerBar::updateVolumeIcon() {
    const double v = m_b->volume();
    const bool muted = m_b->muted();
    m_mute->setIconName(muted || v <= 0 ? QStringLiteral("audio-volume-muted-symbolic")
                        : v < 0.34     ? QStringLiteral("audio-volume-low-symbolic")
                        : v < 0.67     ? QStringLiteral("audio-volume-medium-symbolic")
                                       : QStringLiteral("audio-volume-high-symbolic"));
    m_mute->setToolTip(muted ? tr("Unmute (M)") : tr("Mute (M)"));
    m_volume->setEnabled(true);
}

void PlayerBar::syncTimer() {
    // Polling costs wakeups, so it only runs while a song is playing.
    if (m_b->is_playing()) {
        if (!m_timer.isActive()) m_timer.start();
    } else {
        m_timer.stop();
    }
}

void PlayerBar::tick(bool force) {
    const qint64 pos = m_b->position_ms();
    const qint64 dur = m_b->duration_ms();
    if (dur != m_lastDur || force) {
        m_lastDur = dur;
        m_seek->setRange(0, qMax<qint64>(1, dur));
        m_duration->setText(m_b->format_time(dur));
    }
    m_seek->setValue(pos);
    const qint64 sec = pos / 1000;
    if (sec != m_lastSec || force) {
        m_lastSec = sec;
        if (!m_seek->dragging()) m_elapsed->setText(m_b->format_time(pos));
    }
    emit positionSampled(pos, m_b->is_playing());
}
