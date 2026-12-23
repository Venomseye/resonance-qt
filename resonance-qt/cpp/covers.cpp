#include "covers.h"

#include "theme.h"

#include <QBuffer>
#include <QImageReader>
#include <QPainter>
#include <QPainterPath>
#include <QRunnable>
#include <memory>
#include "resonance-qt/src/bridge.cxxqt.h"

namespace {
constexpr qint64 kBudgetBytes = 96ll * 1024 * 1024;
constexpr qreal kRadiusRatio = 0.14;
constexpr qreal kMaxRadius = 18; // same as the box behind the sung lyric
qreal cornerRadius(int px, qreal dpr) { return qMin(px * kRadiusRatio, kMaxRadius * dpr); }

QString keyFor(const QString &path, int px) { return path + QLatin1Char('|') + QString::number(px); }
} // namespace

CoverCache &CoverCache::i() {
    static CoverCache c;
    return c;
}

CoverCache::CoverCache() : m_cache(int(kBudgetBytes / 1024)) {
    m_pool.setMaxThreadCount(2);
    m_notify.setSingleShot(true);
    m_notify.setInterval(40);
    connect(&m_notify, &QTimer::timeout, this, &CoverCache::updated);
}

void CoverCache::clear() {
    m_cache.clear();
    m_pending.clear();
    ++m_generation;
}

QImage CoverCache::decode(const QString &songPath, int px, bool rounded, qreal dpr) {
    const ::QByteArray raw = resonanceCoverBytes(songPath);
    if (raw.isEmpty()) return {};
    QBuffer buf;
    buf.setData(raw);
    buf.open(QIODevice::ReadOnly);
    QImageReader reader(&buf);
    reader.setAutoTransform(true);
    const QSize src = reader.size();
    if (src.isValid() && !src.isEmpty()) {
        // Let the decoder downscale (fast for JPEG) but keep enough pixels to crop.
        const qreal f = qMax(qreal(px) / src.width(), qreal(px) / src.height());
        if (f < 1.0) reader.setScaledSize(QSize(qMax(px, qRound(src.width() * f)), qMax(px, qRound(src.height() * f))));
    }
    QImage img = reader.read();
    if (img.isNull()) return {};
    img = img.convertToFormat(rounded ? QImage::Format_ARGB32_Premultiplied : QImage::Format_RGB888);
    // Center-crop to a square, then scale.
    const int side = qMin(img.width(), img.height());
    img = img.copy((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    img = img.scaled(px, px, Qt::KeepAspectRatio, Qt::SmoothTransformation);
    if (!rounded) return img;

    QImage out(px, px, QImage::Format_ARGB32_Premultiplied);
    out.fill(Qt::transparent);
    QPainter p(&out);
    p.setRenderHint(QPainter::Antialiasing);
    QPainterPath clip;
    clip.addRoundedRect(QRectF(0, 0, px, px), cornerRadius(px, dpr), cornerRadius(px, dpr));
    p.setClipPath(clip);
    p.drawImage(0, 0, img);
    return out;
}

namespace {
struct Task : QRunnable {
    std::function<void()> fn;
    explicit Task(std::function<void()> f) : fn(std::move(f)) { setAutoDelete(true); }
    void run() override { fn(); }
};
} // namespace

QPixmap CoverCache::placeholder(int size, qreal dpr) {
    static QCache<QString, QPixmap> cache(16);
    const QString key = keyFor(QStringLiteral("placeholder"), qRound(size * dpr));
    if (QPixmap *p = cache.object(key)) return *p;
    const int px = qRound(size * dpr);
    QPixmap pm(px, px);
    pm.fill(Qt::transparent);
    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing);
    p.setPen(Qt::NoPen);
    p.setBrush(Theme::fg(0.08));
    p.drawRoundedRect(QRectF(0, 0, px, px), cornerRadius(px, dpr), cornerRadius(px, dpr));
    const int icon = qRound(size * 0.42);
    p.drawPixmap(QPointF((px - icon * dpr) / 2, (px - icon * dpr) / 2),
                 Icons::pixmap(QStringLiteral("audio-x-generic-symbolic"), Theme::fg(0.45), icon, dpr));
    p.end();
    pm.setDevicePixelRatio(dpr);
    cache.insert(key, new QPixmap(pm));
    return pm;
}

QPixmap CoverCache::get(const QString &songPath, int size, qreal dpr) {
    if (songPath.isEmpty()) return placeholder(size, dpr);
    const int px = qRound(size * dpr);
    const QString key = keyFor(songPath, px);
    if (QPixmap *hit = m_cache.object(key)) {
        // A cached null pixmap means "no cover art": show the placeholder.
        return hit->isNull() ? placeholder(size, dpr) : *hit;
    }
    if (!m_pending.contains(key)) {
        m_pending.insert(key);
        const quint64 gen = m_generation;
        m_pool.start(new Task([this, key, songPath, px, dpr, gen] {
            QImage img = decode(songPath, px, true, dpr);
            QMetaObject::invokeMethod(
                this,
                [this, key, img, gen] {
                    if (gen == m_generation) finished(key, img);
                },
                Qt::QueuedConnection);
        }),
                     ++m_priority); // newest request first
    }
    return {};
}

void CoverCache::finished(const QString &key, const QImage &img) {
    m_pending.remove(key);
    QPixmap *pm = new QPixmap(img.isNull() ? QPixmap() : QPixmap::fromImage(img));
    const int cost = qMax(1, int((img.isNull() ? 64 : img.sizeInBytes()) / 1024));
    m_cache.insert(key, pm, cost);
    if (!m_notify.isActive()) m_notify.start();
}

void CoverCache::requestAccent(const QString &songPath) {
    m_pool.start(new Task([this, songPath] {
        QImage img = decode(songPath, 64, false);
        QMetaObject::invokeMethod(
            this, [this, songPath, img] { emit accentPixels(songPath, img); }, Qt::QueuedConnection);
    }),
                 ++m_priority);
}
