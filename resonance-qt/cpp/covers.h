// Asynchronous album-art loading. Decoding runs on two worker threads, the
// newest request first. Decoded pixmaps live in a byte-budgeted LRU cache so
// scrolling a huge library cannot grow memory without bound.
#pragma once
#include <QCache>
#include <QHash>
#include <QImage>
#include <QObject>
#include <QPixmap>
#include <QSet>
#include <QThreadPool>
#include <QTimer>

class CoverCache : public QObject {
    Q_OBJECT
public:
    static CoverCache &i();

    /// Rounded square cover `size` device-independent px wide. Returns a null
    /// pixmap while it loads (then `updated()` fires); an empty path gives the
    /// placeholder.
    QPixmap get(const QString &songPath, int size, qreal dpr);
    /// Placeholder tile with a music-note icon.
    QPixmap placeholder(int size, qreal dpr);
    /// Decode a tiny RGB version for the accent color; result via `accentPixels`.
    void requestAccent(const QString &songPath);
    void clear();

    /// Unrounded cover, decoded right away (null when the song has none).
    static QImage image(const QString &songPath, int px) { return decode(songPath, px, false); }

signals:
    /// Something new is ready; views repaint (coalesced).
    void updated();
    void accentPixels(const QString &songPath, const QImage &rgb888);

private:
    CoverCache();
    struct Job;
    static QImage decode(const QString &songPath, int px, bool rounded, qreal dpr = 1);
    void finished(const QString &key, const QImage &img);

    QCache<QString, QPixmap> m_cache;
    QSet<QString> m_pending;
    QThreadPool m_pool;
    QTimer m_notify;
    int m_priority = 0;
    quint64 m_generation = 0;
};
