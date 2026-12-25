#include "delegates.h"

#include "covers.h"
#include "models.h"
#include "theme.h"

#include <QMouseEvent>
#include <QScrollBar>
#include <QPainter>
#include <QPainterPath>
#include <QtMath>

static QString elide(const QFontMetrics &fm, const QString &s, int w) { return fm.elidedText(s, Qt::ElideRight, qMax(0, w)); }

static QString mmss(qlonglong ms) {
    const qlonglong s = ms / 1000;
    return QStringLiteral("%1:%2").arg(s / 60).arg(s % 60, 2, 10, QLatin1Char('0'));
}

SongColumns SongColumns::compute(const QRect &row) {
    SongColumns c;
    const QRect in = row.adjusted(24, 0, -24, 0); // list margin 12 + row padding 12
    c.cover = QRect(in.left(), in.top() + (in.height() - 44) / 2, 44, 44);
    c.time = QRect(in.right() - 56, in.top(), 56, in.height());
    const int textLeft = c.cover.right() + 14;
    const int span = qMax(120, c.time.left() - 12 - textLeft);
    c.title = QRect(textLeft, in.top(), int(span * 0.58), in.height());
    c.album = QRect(c.title.right() + 14, in.top(), span - c.title.width() - 14, in.height());
    return c;
}

// ------------------------------------------------------------- TrackDelegate

QSize TrackDelegate::sizeHint(const QStyleOptionViewItem &o, const QModelIndex &) const {
    Q_UNUSED(o); // a list row is stretched to the view's width
    return QSize(100, m_mode == Songs ? SongColumns::kRowHeight : 58);
}

static void paintEqBars(QPainter *p, const QRect &r, qreal phase) {
    p->save();
    p->setPen(Qt::NoPen);
    p->setBrush(Qt::white);
    const int w = 3, gap = 3, n = 3;
    const int total = n * w + (n - 1) * gap;
    const QPointF mid = QRectF(r).center();
    const qreal x0 = mid.x() - total / 2.0;
    for (int i = 0; i < n; ++i) {
        const qreal h = 6 + 12 * (0.5 + 0.5 * qSin((phase + i * 0.31) * 2 * M_PI));
        p->drawRoundedRect(QRectF(x0 + i * (w + gap), mid.y() + 9 - h, w, h), 1.5, 1.5);
    }
    p->restore();
}

void TrackDelegate::paint(QPainter *p, const QStyleOptionViewItem &o, const QModelIndex &idx) const {
    const int r = idx.row();
    if (r == m_to) return;
    p->save();
    if (m_to >= 0) {
        // Rows between the two places start one row off and settle.
        const qreal left = (1 - m_progress) * o.rect.height();
        if (m_from < m_to && r >= m_from && r < m_to) p->translate(0, left);
        else if (m_from > m_to && r > m_to && r <= m_from) p->translate(0, -left);
    }
    p->setRenderHint(QPainter::Antialiasing);
    p->setRenderHint(QPainter::SmoothPixmapTransform);
    const Theme &t = Theme::i();
    const bool playing = idx.data(PlayingRole).toBool();
    const bool hover = !g_keyboardNav && (o.state & QStyle::State_MouseOver);
    const bool selected = o.state & QStyle::State_Selected;
    const QRect rowRect = o.rect.adjusted(12, 1, -12, -1);

    QColor bg = Qt::transparent;
    if (m_mode == Queue && playing) bg = t.accentAlpha(0.16);
    else if (selected) bg = Theme::fg(0.11);
    else if (hover) bg = Theme::fg(0.07);
    if (bg.alpha()) {
        p->setPen(Qt::NoPen);
        p->setBrush(bg);
        p->drawRoundedRect(rowRect, 12, 12);
    }

    const SongColumns c = SongColumns::compute(o.rect);
    const qreal base = m_mode == Queue && idx.data(PlayedRole).toBool() && !hover && !selected ? 0.5 : 1.0;
    p->setOpacity(base);
    const qreal dpr = p->device()->devicePixelRatioF();

    // Cover.
    const QString path = idx.data(PathRole).toString();
    QPixmap cover = CoverCache::i().get(path, 44, dpr);
    if (cover.isNull()) cover = CoverCache::i().placeholder(44, dpr);
    if (playing) p->setOpacity(0.45);
    p->drawPixmap(c.cover, cover);
    p->setOpacity(base);
    if (playing) {
        paintEqBars(p, c.cover, s_eqPhase);
    } else if (hover) {
        p->setPen(Qt::NoPen);
        p->setBrush(QColor(0, 0, 0, 120));
        p->drawRoundedRect(c.cover, 44 * 0.14, 44 * 0.14);
        p->drawPixmap(c.cover.center() - QPoint(10, 10), Icons::pixmap(QStringLiteral("media-playback-start-symbolic"), Qt::white, 20, dpr));
    }

    QFont title = o.font;
    title.setPixelSize(14);
    title.setWeight(playing ? QFont::Bold : QFont::DemiBold);
    QFont sub = o.font;
    sub.setPixelSize(13);
    const QFontMetrics tfm(title), sfm(sub);

    const int textRight = m_mode == Songs ? c.title.right() : c.time.left() - 52;
    const int textW = m_mode == Songs ? c.title.width() : textRight - c.title.left();
    const int gap = 3;
    const int blockH = tfm.height() + gap + sfm.height();
    const int y0 = c.title.top() + (c.title.height() - blockH) / 2;

    p->setFont(title);
    p->setPen(playing ? t.accentText() : t.fg());
    p->drawText(QRect(c.title.left(), y0, textW, tfm.height()), Qt::AlignLeft | Qt::AlignVCenter,
                elide(tfm, idx.data(TitleRole).toString(), textW));
    p->setFont(sub);
    p->setPen(Theme::dim());
    p->drawText(QRect(c.title.left(), y0 + tfm.height() + gap, textW, sfm.height()), Qt::AlignLeft | Qt::AlignVCenter,
                elide(sfm, idx.data(ArtistRole).toString(), textW));

    if (m_mode == Songs) {
        p->drawText(QRect(c.album.left(), c.album.top(), c.album.width(), c.album.height()), Qt::AlignLeft | Qt::AlignVCenter,
                    elide(sfm, idx.data(AlbumRole).toString(), c.album.width()));
    }
    QFont num = sub;
    p->setFont(num);
    p->setPen(Theme::dim());
    const QRect time = m_mode == Queue ? c.time.translated(-40, 0) : c.time;
    p->drawText(time, Qt::AlignRight | Qt::AlignVCenter, mmss(idx.data(DurationRole).toLongLong()));
    if (m_mode == Queue) {
        p->setOpacity(1.0);
        p->setPen(Qt::NoPen);
        p->setBrush(hover || selected ? t.fg() : Theme::dim());
        const QPointF mid = QRectF(menuRect(o.rect)).center();
        for (int i = -1; i <= 1; ++i) p->drawEllipse(mid + QPointF(0, i * 6), 2, 2);
    }
    p->restore();
}

// ------------------------------------------------------------- AlbumDelegate

QRect AlbumDelegate::coverRect(const QRect &cell) {
    return QRect(cell.left() + (cell.width() - kCover) / 2, cell.top() + 10, kCover, kCover);
}

QRect AlbumDelegate::playRect(const QRect &cell) {
    const QRect c = coverRect(cell);
    return QRect(c.right() - 44 - 10, c.bottom() - 44 - 10, 44, 44);
}

void AlbumDelegate::paint(QPainter *p, const QStyleOptionViewItem &o, const QModelIndex &idx) const {
    p->save();
    p->setRenderHint(QPainter::Antialiasing);
    p->setRenderHint(QPainter::SmoothPixmapTransform);
    const Theme &t = Theme::i();
    const bool hover = !g_keyboardNav && (o.state & QStyle::State_MouseOver);
    const bool focus = o.state & QStyle::State_HasFocus;
    const qreal dpr = p->device()->devicePixelRatioF();

    QRect cell = o.rect.adjusted(4, 4, -4, -4);
    if (hover) {
        p->setPen(Qt::NoPen);
        p->setBrush(Theme::fg(0.05));
        p->drawRoundedRect(cell, 18, 18);
        cell.translate(0, -3); // lift
    }
    if (focus) {
        p->setPen(QPen(t.accentText(), 2));
        p->setBrush(Qt::NoBrush);
        p->drawRoundedRect(o.rect.adjusted(5, 5, -5, -5), 18, 18);
    }
    const QRect cr = coverRect(cell);
    // Soft shadow: stacked translucent rounded rects.
    p->setPen(Qt::NoPen);
    for (int i = 5; i >= 1; --i) {
        p->setBrush(QColor(0, 0, 0, hover ? 26 : 16));
        p->drawRoundedRect(cr.adjusted(-i, -i + (hover ? 7 : 3), i, i + (hover ? 7 : 3)), kCover * 0.14 + i, kCover * 0.14 + i);
    }
    QPixmap cover = CoverCache::i().get(idx.data(PathRole).toString(), kCover, dpr);
    if (cover.isNull()) cover = CoverCache::i().placeholder(kCover, dpr);
    p->drawPixmap(cr, cover);

    if (hover) {
        const QRect pr = playRect(cell);
        p->setBrush(t.accent());
        p->drawEllipse(pr);
        p->drawPixmap(pr.center() - QPoint(13, 13) + QPoint(1, 0),
                      Icons::pixmap(QStringLiteral("media-playback-start-symbolic"), Qt::white, 26, dpr));
    }

    QFont title = o.font;
    title.setPixelSize(14);
    title.setBold(true);
    QFont sub = o.font;
    sub.setPixelSize(13);
    const QFontMetrics tfm(title), sfm(sub);
    const int w = kCover;
    const int tx = cr.left();
    p->setFont(title);
    p->setPen(t.fg());
    p->drawText(QRect(tx, cr.bottom() + 10, w, tfm.height()), Qt::AlignLeft | Qt::AlignVCenter,
                elide(tfm, idx.data(TitleRole).toString(), w));
    p->setFont(sub);
    p->setPen(Theme::dim());
    p->drawText(QRect(tx, cr.bottom() + 10 + tfm.height() + 1, w, sfm.height()), Qt::AlignLeft | Qt::AlignVCenter,
                elide(sfm, idx.data(ArtistRole).toString(), w));
    p->restore();
}

// ----------------------------------------------------------------- AlbumView

AlbumView::AlbumView(QWidget *parent) : QListView(parent) {
    setViewMode(QListView::IconMode);
    setResizeMode(QListView::Adjust);
    setMovement(QListView::Static);
    setUniformItemSizes(true);
    setSelectionMode(QAbstractItemView::SingleSelection);
    setMouseTracking(true);
    setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    setVerticalScrollMode(QAbstractItemView::ScrollPerPixel);
    verticalScrollBar()->setSingleStep(40);
    setFrameShape(QFrame::NoFrame);
    setSpacing(4);
    setViewportMargins(14, 10, 4, 20);
}

void AlbumView::resizeEvent(QResizeEvent *e) {
    QListView::resizeEvent(e);
    // Spread leftover width evenly so cards stay centered.
    const int avail = viewport()->width() - 8;
    const int cols = qMax(1, avail / AlbumDelegate::kCard);
    const int extra = (avail - cols * AlbumDelegate::kCard) / cols;
    setGridSize(QSize(AlbumDelegate::kCard + qMax(0, extra), AlbumDelegate::kCard + 62));
}

void AlbumView::mouseMoveEvent(QMouseEvent *e) {
    QListView::mouseMoveEvent(e);
    const QModelIndex i = indexAt(e->pos());
    setCursor(i.isValid() ? Qt::PointingHandCursor : Qt::ArrowCursor);
}

void AlbumView::mouseReleaseEvent(QMouseEvent *e) {
    const QModelIndex i = indexAt(e->pos());
    if (i.isValid() && e->button() == Qt::LeftButton) {
        QRect cell = visualRect(i).adjusted(4, 4, -4, -4);
        cell.translate(0, -3);
        if (AlbumDelegate::playRect(cell).contains(e->pos())) {
            emit playRequested(i.row());
            return;
        }
    }
    QListView::mouseReleaseEvent(e);
}
