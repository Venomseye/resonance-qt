// List models over the Rust backend. Rows are fetched on demand from the
// backend, so a library of any size costs no memory here.
#pragma once
#include <QAbstractListModel>
#include <QMimeData>

class Backend;

enum Roles { TitleRole = Qt::UserRole + 1, ArtistRole, AlbumRole, PathRole, DurationRole, PlayingRole, CountRole, PlayedRole };

class SongsModel : public QAbstractListModel {
    Q_OBJECT
public:
    explicit SongsModel(Backend *b, QObject *parent = nullptr);
    int rowCount(const QModelIndex &parent = {}) const override;
    QVariant data(const QModelIndex &index, int role) const override;
    void reload();
    void setNowPath(const QString &p) { m_now = p; }

private:
    Backend *m_b;
    QString m_now;
    int m_rows = 0;
};

class AlbumsModel : public QAbstractListModel {
    Q_OBJECT
public:
    explicit AlbumsModel(Backend *b, QObject *parent = nullptr);
    int rowCount(const QModelIndex &parent = {}) const override;
    QVariant data(const QModelIndex &index, int role) const override;
    void reload();

private:
    Backend *m_b;
    int m_rows = 0;
};

/// Play queue with drag-and-drop reordering.
class QueueModel : public QAbstractListModel {
    Q_OBJECT
public:
    explicit QueueModel(Backend *b, QObject *parent = nullptr);
    int rowCount(const QModelIndex &parent = {}) const override;
    QVariant data(const QModelIndex &index, int role) const override;
    Qt::ItemFlags flags(const QModelIndex &index) const override;
    Qt::DropActions supportedDropActions() const override { return Qt::MoveAction; }
    QStringList mimeTypes() const override;
    QMimeData *mimeData(const QModelIndexList &indexes) const override;
    bool dropMimeData(const QMimeData *data, Qt::DropAction action, int row, int column, const QModelIndex &parent) override;
    void reload();

private:
    Backend *m_b;
    int m_rows = 0;
};
