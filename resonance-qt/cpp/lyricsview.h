// The lyrics page: a drifting colored glow behind smoothly scrolling lines,
// with word-by-word feathered highlighting for word-timed lyrics.
#pragma once
#include <QColor>
#include <QElapsedTimer>
#include <QImage>
#include <QTextLayout>
#include <QTimer>
#include <QWidget>
#include <memory>
#include <vector>

class Backend;

class LyricsView : public QWidget {
    Q_OBJECT
public:
    explicit LyricsView(Backend *b, QWidget *parent = nullptr);

    /// Re-read lyrics from the backend (after a track or offset change).
    void reload();
    bool hasLyrics() const { return !m_lines.empty(); }
    bool hasTranslation() const;
    bool hasRomanization() const;
    /// Playback position in ms from the backend, sampled by the player bar.
    void setPosition(qint64 ms, bool playing);
    /// True while the page is on screen; animation only runs then.
    void setActive(bool on);
    void setDisplay(bool translation, bool romanization);
    /// Reserve space on the left (the cover panel sits there).
    void setInset(int px);
    /// Left edge of the panel + lyrics block, so the panel can sit there.
    // (the panel's own 40 px margin is why 40 is subtracted as well).
    int blockLeft() const { return m_inset > 0 ? qRound(m_x0) - m_inset - 40 : 0; }

signals:
    void seekRequested(qint64 ms);
    void reloaded();

protected:
    void paintEvent(QPaintEvent *) override;
    void resizeEvent(QResizeEvent *) override;
    void mousePressEvent(QMouseEvent *) override;
    void mouseReleaseEvent(QMouseEvent *) override;
    void mouseMoveEvent(QMouseEvent *) override;
    void wheelEvent(QWheelEvent *) override;

private:
    // Same motion curve as the GTK view: a cubic Hermite that keeps its speed
    // when retargeted and lands softly.
    struct Tween {
        qreal from = 0, to = 0, v0 = 0, t0 = 0, dur = 0;
        qreal get(qreal now) const;
        void go(qreal target, qreal now, qreal delay, qreal duration);
        bool moving(qreal now) const { return dur > 0 && now < t0 + dur; }
    };
    struct Word {
        qint64 start, end;
        QString text;
    };
    struct Box {
        QString text;
        qint64 start, end;
        qreal x, y, w;
        QImage glow;
    };
    struct Flow {
        std::vector<Box> boxes;
        qreal h = 0, trail = 0, w = 0; // w: widest row
    };
    struct Line {
        qint64 start = 0, end = 0;
        bool alignEnd = false, instrumental = false;
        QString text, translation, romanization;
        std::vector<Word> words, bgWords;
        Flow main, bg;
        std::unique_ptr<QTextLayout> plain, ro, tr;
        qreal bgY = 0, roY = 0, trY = 0, h = 40, trail = 0, w = 0;
        Tween y, scale, alpha, blur, focus, hm;
        qreal hover = 0;
        QRectF rect; // last drawn area, for hit testing
        QImage soft; // cached blurred copy
        int softKey = -1;
    };

    void layoutLines();
    void layoutOne(Line &l);
    Flow flowWords(const std::vector<Word> &words, const QFont &f, bool end) const;
    void sync(qreal est, bool snap);
    void retarget(bool snap);
    void tick();
    void updateTimer();
    void paintGlow(QPainter &p);
    void paintFrame();
    void paintStatus(QPainter &p);
    void paintLine(QPainter &p, Line &l, int index);
    void paintContent(QPainter &p, Line &l, qreal focus);
    void paintFlow(QPainter &p, Flow &flow, qreal y0, const QFont &f, qreal focus, qreal mult);
    qreal now() const { return m_clock.elapsed() / 1000.0; }
    qint64 position() const;
    int lineAt(const QPointF &pos) const;
    int m_inset = 0;

    Backend *m_b;
    std::vector<Line> m_lines;
    bool m_synced = false;
    QString m_state;
    QString m_status;
    bool m_showTr = true, m_showRo = false;

    // playback
    qint64 m_pos = 0;
    bool m_playing = false;
    QElapsedTimer m_posClock;

    // layout and motion
    qreal m_textW = 600, m_base = 40, m_x0 = 36, m_contentH = 0;
    qreal m_est = 0, m_userOff = 0, m_holdUntil = 0, m_pulse = 0;
    bool m_snap = true, m_moving = false;
    int m_anchor = -1, m_hovered = -1;
    QList<int> m_activeIdx;

    // animation
    QTimer m_timer;
    QElapsedTimer m_clock, m_frameClock;
    qreal m_time = 0, m_nextFrame = 0;
    bool m_visible = false;
    QList<QColor> m_glow;
    int m_pressLine = -1;
    QPointF m_pressPos;

protected:
    void leaveEvent(QEvent *) override;
};
