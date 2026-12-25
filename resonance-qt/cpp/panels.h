// Panels that need their own QObject (moc) and are only used by MainWindow.
#pragma once
#include <QPainter>
#include <QVariantAnimation>
#include "covers.h"
#include "delegates.h"
#include "lyricsview.h"
#include "theme.h"
#include "widgets.h"

#include <QHBoxLayout>
#include <QLabel>
#include <QMouseEvent>
#include <QPainter>
#include <QPushButton>
#include <QVBoxLayout>
#include "resonance-qt/src/bridge.cxxqt.h"

using namespace Qt::StringLiterals;


/// Column header of the songs list; click to sort.
class SortHeader : public QWidget {
    Q_OBJECT
public:
    explicit SortHeader(Backend *b, QWidget *parent = nullptr) : QWidget(parent), m_b(b) {
        setFixedHeight(34);
        setMouseTracking(true);
        setCursor(Qt::PointingHandCursor);
        connect(&Theme::i(), &Theme::changed, this, qOverload<>(&QWidget::update));
    }

signals:
    void sorted();

protected:
    struct Cell {
        int col;
        QString text;
        QRect rect;
        Qt::Alignment align;
    };
    QList<Cell> cells() const {
        const SongColumns c = SongColumns::compute(QRect(0, 0, width(), height()));
        return {{0, tr("Title"), QRect(c.title.left(), 0, 70, height()), Qt::AlignLeft},
                {1, tr("Artist"), QRect(c.title.left() + 78, 0, 80, height()), Qt::AlignLeft},
                {2, tr("Album"), QRect(c.album.left(), 0, c.album.width(), height()), Qt::AlignLeft},
                {3, tr("Time"), QRect(c.time.left(), 0, c.time.width(), height()), Qt::AlignRight}};
    }
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing);
        p.fillRect(QRect(24, height() - 1, width() - 48, 1), Theme::fg(0.1));
        QFont f = font();
        f.setPixelSize(12);
        f.setBold(true);
        p.setFont(f);
        const QFontMetrics fm(f);
        const int sorted = m_b->sort_column();
        const bool asc = m_b->sort_ascending();
        const qreal dpr = devicePixelRatioF();
        for (const Cell &c : cells()) {
            const bool on = c.col == sorted;
            const QColor col = on ? Theme::i().accentText() : (c.col == m_hover ? Theme::fg() : Theme::fg(0.74));
            const int tw = fm.horizontalAdvance(c.text);
            const int iw = on ? 14 : 0;
            int x = c.align & Qt::AlignRight ? c.rect.right() - tw - iw : c.rect.left();
            p.setPen(col);
            p.drawText(QRect(x, 0, tw + 2, height()), Qt::AlignVCenter, c.text);
            if (on)
                p.drawPixmap(QPointF(x + tw + 4, (height() - 12) / 2.0),
                             Icons::pixmap(asc ? u"pan-up-symbolic"_s : u"pan-down-symbolic"_s, col, 12, dpr));
        }
    }
    void mouseMoveEvent(QMouseEvent *e) override {
        int h = -1;
        for (const Cell &c : cells())
            if (c.rect.contains(e->pos())) h = c.col;
        if (h != m_hover) {
            m_hover = h;
            update();
        }
    }
    void leaveEvent(QEvent *) override {
        m_hover = -1;
        update();
    }
    void mouseReleaseEvent(QMouseEvent *e) override {
        for (const Cell &c : cells())
            if (c.rect.contains(e->pos())) {
                m_b->sort_by(c.col);
                update();
                emit sorted();
                return;
            }
    }

private:
    Backend *m_b;
    int m_hover = -1;
};

/// Square cover that blends from the previous picture into the next one.
class CoverFade : public QWidget {
public:
    explicit CoverFade(QWidget *parent) : QWidget(parent) {
        m_anim.setStartValue(0.0);
        m_anim.setEndValue(1.0);
        m_anim.setDuration(300);
        m_anim.setEasingCurve(QEasingCurve::InOutSine);
        connect(&m_anim, &QVariantAnimation::valueChanged, this, [this] { update(); });
        connect(&m_anim, &QAbstractAnimation::finished, this, [this] {
            m_old = QPixmap(); // don't keep the previous cover in memory
            update();
        });
    }

    bool isEmpty() const { return m_new.isNull(); }

    void setCover(const QPixmap &pm, bool fade) {
        m_anim.stop();
        m_old = fade && isVisible() ? m_new : QPixmap();
        m_new = pm;
        if (!m_old.isNull()) m_anim.start();
        update();
    }

protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        p.setRenderHint(QPainter::SmoothPixmapTransform);
        if (!m_old.isNull()) {
            p.drawPixmap(rect(), m_old);
            p.setOpacity(m_anim.currentValue().toReal());
        }
        p.drawPixmap(rect(), m_new);
    }

private:
    QPixmap m_old, m_new;
    QVariantAnimation m_anim;
};

/// Lyrics page: the lyrics view with the cover and controls on its left.
class LyricsPanel : public LyricsView {
    Q_OBJECT
public:
    explicit LyricsPanel(Backend *b, QWidget *parent = nullptr) : LyricsView(b, parent), m_b(b) {
        m_panel = new QWidget(this);
        auto *l = new QVBoxLayout(m_panel);
        l->setContentsMargins(kSide, 24, kSide, 24);
        l->setSpacing(6);
        m_cover = new CoverFade(m_panel);
        m_cover->setFixedSize(m_coverSize, m_coverSize);
        m_title = new QLabel(m_panel);
        m_title->setObjectName("npTitle");
        m_title->setWordWrap(true);
        m_artist = new QLabel(m_panel);
        m_artist->setObjectName("npArtist");
        m_artist->setWordWrap(true);
        m_album = new QLabel(m_panel);
        m_album->setObjectName("dim");
        m_album->setWordWrap(true);
        m_source = new QLabel(m_panel);
        m_source->setObjectName("dim");
        m_source->setWordWrap(true);
        QFont sf = m_source->font();
        sf.setPixelSize(12);
        m_source->setFont(sf);
        l->addStretch();
        l->addWidget(m_cover);
        l->addSpacing(10);
        l->addWidget(m_title);
        l->addWidget(m_artist);
        l->addWidget(m_album);
        l->addSpacing(8);
        l->addWidget(m_source);
        l->addSpacing(8);

        // Controls that do not apply are hidden but keep their space, so the
        // cover does not jump between songs.
        auto keepSpace = [](QWidget *w) {
            QSizePolicy p = w->sizePolicy();
            p.setRetainSizeWhenHidden(true);
            w->setSizePolicy(p);
        };
        m_syncRow = new QWidget(m_panel);
        keepSpace(m_syncRow);
        auto *sync = new QHBoxLayout(m_syncRow);
        // Pull the 34 px button left so its 16 px icon lines up with the cover.
        sync->setContentsMargins(-9, 0, 0, 0);
        sync->setSpacing(2);
        m_minus = new IconButton(u"list-remove-symbolic"_s, 16, 34, IconButton::Plain, m_syncRow);
        m_plus = new IconButton(u"list-add-symbolic"_s, 16, 34, IconButton::Plain, m_syncRow);
        m_reset = new IconButton(u"edit-undo-symbolic"_s, 16, 34, IconButton::Plain, m_syncRow);
        m_minus->setToolTip(tr("Lyrics earlier (Ctrl+[)"));
        m_plus->setToolTip(tr("Lyrics later (Ctrl+])"));
        m_reset->setToolTip(tr("Reset timing"));
        m_offset = new QLabel(m_syncRow);
        m_offset->setObjectName("dim");
        m_offset->setAlignment(Qt::AlignCenter);
        m_offset->setMinimumWidth(92);
        sync->addWidget(m_minus);
        sync->addWidget(m_offset);
        sync->addWidget(m_plus);
        sync->addWidget(m_reset);
        sync->addStretch();
        l->addWidget(m_syncRow);

        m_tr = new QPushButton(tr("Translation"), m_panel);
        m_ro = new QPushButton(tr("Romanization"), m_panel);
        for (QPushButton *b : {m_tr, m_ro}) {
            b->setCheckable(true);
            b->setCursor(Qt::PointingHandCursor);
        }
        auto *tg = new QHBoxLayout;
        tg->setSpacing(6);
        tg->addWidget(m_tr);
        tg->addWidget(m_ro);
        tg->addStretch();
        auto *toggles = new QWidget(m_panel);
        toggles->setLayout(tg);
        tg->setContentsMargins(0, 0, 0, 0);
        toggles->setMinimumHeight(m_tr->sizeHint().height());
        l->addWidget(toggles);
        l->addStretch();

        connect(m_minus, &QAbstractButton::clicked, this, [this] { m_b->shift_lyrics(-250, false); });
        connect(m_plus, &QAbstractButton::clicked, this, [this] { m_b->shift_lyrics(250, false); });
        connect(m_reset, &QAbstractButton::clicked, this, [this] { m_b->shift_lyrics(0, true); });
        auto apply = [this] {
            m_b->set_lyrics_display(m_tr->isChecked(), m_ro->isChecked());
            setDisplay(m_tr->isChecked(), m_ro->isChecked());
        };
        connect(m_tr, &QPushButton::toggled, this, apply);
        connect(m_ro, &QPushButton::toggled, this, apply);
        connect(&CoverCache::i(), &CoverCache::updated, this, [this] { refreshCover(); });
        m_tr->setChecked(m_b->show_translation());
        m_ro->setChecked(m_b->show_romanization());
        m_panel->setAttribute(Qt::WA_TranslucentBackground);
        connect(this, &LyricsView::reloaded, this, [this] { refreshLyricsInfo(); });
        refresh();
    }

    void refresh() {
        const bool has = m_b->has_track();
        m_title->setText(has ? QString(m_b->now_title()) : tr("Nothing playing"));
        m_artist->setText(m_b->now_artist());
        m_album->setText(m_b->now_album());
        m_path = m_b->now_path();
        refreshCover();
        refreshLyricsInfo();
    }

    void refreshLyricsInfo() {
        m_source->setText(m_b->lyrics_description());
        const bool synced = m_b->lyrics_synced();
        const qint64 off = m_b->lyrics_offset_ms();
        m_offset->setText(tr("Sync %1%2 s").arg(off >= 0 ? u"+"_s : u"−"_s).arg(qAbs(off) / 1000.0, 0, 'f', 2));
        m_minus->setEnabled(synced);
        m_plus->setEnabled(synced);
        m_reset->setEnabled(synced && off != 0);
        m_syncRow->setVisible(synced);
        m_tr->setVisible(hasTranslation());
        m_ro->setVisible(hasRomanization());
    }

protected:
    void resizeEvent(QResizeEvent *e) override {
        const bool wide = width() >= 900;
        m_panel->setVisible(wide);
        const int margin = qMax(kSide, width() * 6 / 100);
        // The cover takes about a third of the space between the margins.
        const int share = (width() - 2 * margin - 2 * kSide) * 35 / 100;
        // Steps of 20 px, so resizing does not decode a new cover for every pixel.
        const int cover = qBound(180, qMin(share, height() - 360) / 20 * 20, 600);
        if (cover != m_coverSize) {
            m_coverSize = cover;
            m_cover->setFixedSize(cover, cover);
            refreshCover();
        }
        m_panel->setGeometry(0, 0, cover + 2 * kSide, height());
        setInset(wide ? cover + 2 * kSide : 0);
        LyricsView::resizeEvent(e);
        m_panel->move(blockLeft(), 0);
    }

private:
    void refreshCover() {
        const qreal dpr = devicePixelRatioF();
        const bool sameSong = m_path == m_shownPath, sameSize = m_coverSize == m_shownSize;
        // Called whenever any cover finishes loading: nothing to do if ours is up.
        if (sameSong && sameSize) return;
        QPixmap pm = CoverCache::i().get(m_path, m_coverSize, dpr);
        if (pm.isNull()) {
            // Still loading: keep the old picture until the new one is ready.
            if (m_cover->isEmpty()) m_cover->setCover(CoverCache::i().placeholder(m_coverSize, dpr), false);
            return;
        }
        // Fade between songs, not when the window is merely resized.
        m_cover->setCover(pm, !sameSong);
        m_shownPath = m_path;
        m_shownSize = m_coverSize;
    }
    static constexpr int kSide = 40;
    QWidget *m_syncRow = nullptr;
    int m_coverSize = 260;
    Backend *m_b;
    QWidget *m_panel;
    CoverFade *m_cover;
    QString m_shownPath;
    int m_shownSize = 0;
    QLabel *m_title, *m_artist, *m_album, *m_source, *m_offset;
    IconButton *m_minus, *m_plus, *m_reset;
    QPushButton *m_tr, *m_ro;
    QString m_path;
};

