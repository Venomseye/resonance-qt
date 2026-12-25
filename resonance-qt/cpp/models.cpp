#include "models.h"

#include "resonance-qt/src/bridge.cxxqt.h"

static constexpr const char *kMime = "application/x-resonance-queue-row";

// ---------------------------------------------------------------------- Songs

SongsModel::SongsModel(Backend *b, QObject *parent) : QAbstractListModel(parent), m_b(b) {}

int SongsModel::rowCount(const QModelIndex &parent) const { return parent.isValid() ? 0 : m_rows; }

QVariant SongsModel::data(const QModelIndex &index, int role) const {
    if (!index.isValid() || index.row() >= m_rows) return {};
    const int r = index.row();
    switch (role) {
    case TitleRole:
    case Qt::DisplayRole: return m_b->song_title(r);
    case ArtistRole: return m_b->song_artist(r);
    case AlbumRole: return m_b->song_album(r);
    case PathRole: return m_b->song_path(r);
    case DurationRole: return qlonglong(m_b->song_duration(r));
    case PlayingRole: return !m_now.isEmpty() && m_b->song_path(r) == m_now;
    }
    return {};
}

void SongsModel::reload() {
    beginResetModel();
    m_rows = m_b->songs_count();
    endResetModel();
}

// --------------------------------------------------------------------- Albums

AlbumsModel::AlbumsModel(Backend *b, QObject *parent) : QAbstractListModel(parent), m_b(b) {}

int AlbumsModel::rowCount(const QModelIndex &parent) const { return parent.isValid() ? 0 : m_rows; }

QVariant AlbumsModel::data(const QModelIndex &index, int role) const {
    if (!index.isValid() || index.row() >= m_rows) return {};
    const int r = index.row();
    switch (role) {
    case TitleRole:
    case Qt::DisplayRole: return m_b->album_title(r);
    case ArtistRole: return m_b->album_artist(r);
    case PathRole: return m_b->album_cover_path(r);
    case CountRole: return m_b->album_track_count(r);
    }
    return {};
}

void AlbumsModel::reload() {
    beginResetModel();
    m_rows = m_b->albums_count();
    endResetModel();
}

// ---------------------------------------------------------------------- Queue

QueueModel::QueueModel(Backend *b, QObject *parent) : QAbstractListModel(parent), m_b(b) {}

int QueueModel::rowCount(const QModelIndex &parent) const { return parent.isValid() ? 0 : m_rows; }

QVariant QueueModel::data(const QModelIndex &index, int role) const {
    if (!index.isValid() || index.row() >= m_rows) return {};
    const int r = index.row();
    switch (role) {
    case TitleRole:
    case Qt::DisplayRole: return m_b->queue_title(r);
    case ArtistRole: return m_b->queue_artist(r);
    case PathRole: return m_b->queue_path(r);
    case DurationRole: return qlonglong(m_b->queue_duration(r));
    case PlayingRole: return r == m_b->queue_position();
    case PlayedRole: return r < m_b->queue_position();
    }
    return {};
}

Qt::ItemFlags QueueModel::flags(const QModelIndex &index) const {
    Qt::ItemFlags f = QAbstractListModel::flags(index);
    return index.isValid() ? (f | Qt::ItemIsDragEnabled) : (f | Qt::ItemIsDropEnabled);
}

QStringList QueueModel::mimeTypes() const { return {QString::fromLatin1(kMime)}; }

QMimeData *QueueModel::mimeData(const QModelIndexList &indexes) const {
    if (indexes.size() != 1) return nullptr; // dragging moves one song at a time
    auto *m = new QMimeData;
    m->setData(QString::fromLatin1(kMime), QByteArray::number(indexes.first().row()));
    return m;
}

bool QueueModel::dropMimeData(const QMimeData *data, Qt::DropAction action, int row, int, const QModelIndex &parent) {
    if (action != Qt::MoveAction || !data->hasFormat(QString::fromLatin1(kMime))) return false;
    const int from = data->data(QString::fromLatin1(kMime)).toInt();
    int to = row >= 0 ? row : (parent.isValid() ? parent.row() : m_rows);
    if (to > from) --to; // the row is removed before it is re-inserted
    to = qBound(0, to, m_rows - 1);
    if (from != to) m_b->queue_move(from, to);
    return false; // the backend emits queue_changed and the model reloads
}

void QueueModel::reload() {
    const int n = m_b->queue_count();
    if (n == m_rows) {
        // Same length (track change, reorder): keep selection and scroll position.
        if (n > 0) emit dataChanged(index(0), index(n - 1));
        return;
    }
    beginResetModel();
    m_rows = n;
    endResetModel();
}
