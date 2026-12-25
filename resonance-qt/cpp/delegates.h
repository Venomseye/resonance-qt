// Painters for song rows, queue rows and album cards.
#pragma once
#include <QListView>
#include <QStyledItemDelegate>

/// Column geometry shared by the songs list and its sort header.
struct SongColumns {
    QRect cover, title, album, time;
    static SongColumns compute(const QRect &row);
    static constexpr int kRowHeight = 60;
};

/// True while the lists are being driven by the keyboard: a resting pointer
/// must not highlight a second row.
inline bool g_keyboardNav = false;

class TrackDelegate : public QStyledItemDelegate {
    Q_OBJECT
public:
    /// The "more actions" button of a queue row, inside the row's rectangle.
    static QRect menuRect(const QRect &row) { return QRect(row.right() - 24 - 28, row.center().y() - 14, 28, 28); }
    enum Mode { Songs, Queue };
    TrackDelegate(Mode mode, QObject *parent = nullptr) : QStyledItemDelegate(parent), m_mode(mode) {}
    void paint(QPainter *p, const QStyleOptionViewItem &o, const QModelIndex &i) const override;
    QSize sizeHint(const QStyleOptionViewItem &o, const QModelIndex &) const override;
    /// Animation phase of the "now playing" bars (0..1).
    static void setEqPhase(qreal p) { s_eqPhase = p; }

    /// A row moved from `from` to `to`; `progress` runs 0..1. The moved row is
    /// left blank here because a copy of it flies over the list.
    void setSlide(int from, int to, qreal progress) { m_from = from, m_to = to, m_progress = progress; }
    void endSlide() { m_from = m_to = -1; }

private:
    Mode m_mode;
    static inline qreal s_eqPhase = 0;
    int m_from = -1, m_to = -1;
    qreal m_progress = 1;
};

class AlbumDelegate : public QStyledItemDelegate {
    Q_OBJECT
public:
    explicit AlbumDelegate(QObject *parent = nullptr) : QStyledItemDelegate(parent) {}
    void paint(QPainter *p, const QStyleOptionViewItem &o, const QModelIndex &i) const override;
    QSize sizeHint(const QStyleOptionViewItem &, const QModelIndex &) const override { return QSize(kCard, kCard + 62); }
    static constexpr int kCard = 196;
    static constexpr int kCover = 164;
    static QRect coverRect(const QRect &cell);
    static QRect playRect(const QRect &cell);
};

/// Grid of albums; a click on the round play button plays the album.
class AlbumView : public QListView {
    Q_OBJECT
public:
    explicit AlbumView(QWidget *parent = nullptr);

signals:
    void playRequested(int row);

protected:
    void mouseReleaseEvent(QMouseEvent *) override;
    void mouseMoveEvent(QMouseEvent *) override;
    void resizeEvent(QResizeEvent *) override;
};
