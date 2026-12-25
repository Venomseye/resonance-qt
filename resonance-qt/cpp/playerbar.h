// Bottom bar: now playing, transport, seek slider, volume.
#pragma once
#include <QLabel>
#include <QTimer>
#include <QWidget>

class Backend;
class IconButton;
class Slider;
class BadgeButton;

/// Single-line label that elides instead of growing the layout.
class ElidedLabel : public QLabel {
    Q_OBJECT
public:
    explicit ElidedLabel(QWidget *parent = nullptr) : QLabel(parent) {
        setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
        setMinimumWidth(40);
    }
    void setFullText(const QString &s);

protected:
    void resizeEvent(QResizeEvent *e) override;

private:
    QString m_full;
};

class BadgeButton : public QWidget {
    Q_OBJECT
public:
    explicit BadgeButton(QWidget *parent = nullptr);
    void setBadge(const QString &text, bool hires);
    QSize sizeHint() const override;

signals:
    void clicked();

protected:
    void paintEvent(QPaintEvent *) override;
    void mouseReleaseEvent(QMouseEvent *) override;
    void enterEvent(QEnterEvent *) override { update(); }
    void leaveEvent(QEvent *) override { update(); }

private:
    QString m_text;
    bool m_hires = false;
};

class PlayerBar : public QWidget {
    Q_OBJECT
public:
    /// The timer is off while paused, so a seek must ask for a redraw. The
    /// short delay lets the player finish moving first.
    void refreshAfterSeek() { QTimer::singleShot(150, this, [this] { tick(true); }); }
    explicit PlayerBar(Backend *b, QWidget *parent = nullptr);

    void refreshTrack();
    void refreshState();
    void refreshSettings();
    void refreshBadge();
    /// Whether the position timer should run (it is off while paused).
    void syncTimer();

signals:
    void infoRequested();
    /// Playback position, sampled every 40 ms while playing.
    void positionSampled(qint64 ms, bool playing);
    void trackClicked();

protected:
    void paintEvent(QPaintEvent *) override;
    void mouseReleaseEvent(QMouseEvent *) override;

private:
    void tick(bool force = false);
    void updateVolumeIcon();
    void applyCover();

    Backend *m_b;
    QTimer m_timer;
    ElidedLabel *m_title, *m_artist;
    QLabel *m_cover, *m_elapsed, *m_duration;
    BadgeButton *m_badge;
    IconButton *m_shuffle, *m_prev, *m_play, *m_next, *m_repeat, *m_info, *m_mute;
    Slider *m_seek, *m_volume;
    qint64 m_lastSec = -1, m_lastDur = -1;
    QString m_coverPath;
};
