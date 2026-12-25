// MPRIS: media keys, desktop media widgets and playerctl.
#pragma once
#include "covers.h"
#include "resonance-qt/src/bridge.cxxqt.h"

#include <QCoreApplication>
#include <QDBusAbstractAdaptor>
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusObjectPath>
#include <QDir>
#include <QFile>
#include <QUrl>
#include <QVariantMap>
#include <QWidget>

class MprisRoot : public QDBusAbstractAdaptor {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.mpris.MediaPlayer2")
    Q_PROPERTY(bool CanQuit READ yes CONSTANT)
    Q_PROPERTY(bool CanRaise READ yes CONSTANT)
    Q_PROPERTY(bool HasTrackList READ no CONSTANT)
    Q_PROPERTY(QString Identity READ identity CONSTANT)
    Q_PROPERTY(QStringList SupportedUriSchemes READ none CONSTANT)
    Q_PROPERTY(QStringList SupportedMimeTypes READ none CONSTANT)
public:
    explicit MprisRoot(QWidget *window) : QDBusAbstractAdaptor(window), m_window(window) {}
    bool yes() const { return true; }
    bool no() const { return false; }
    QString identity() const { return QStringLiteral("Resonance"); }
    QStringList none() const { return {}; }

public slots:
    void Raise() {
        m_window->setWindowState(m_window->windowState() & ~Qt::WindowMinimized);
        m_window->show();
        m_window->raise();
        m_window->activateWindow();
    }
    void Quit() { m_window->close(); }

private:
    QWidget *m_window;
};

class MprisPlayer : public QDBusAbstractAdaptor {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.mpris.MediaPlayer2.Player")
    Q_PROPERTY(QString PlaybackStatus READ status)
    Q_PROPERTY(QString LoopStatus READ loop WRITE setLoop)
    Q_PROPERTY(double Rate READ rate)
    Q_PROPERTY(double MinimumRate READ rate)
    Q_PROPERTY(double MaximumRate READ rate)
    Q_PROPERTY(bool Shuffle READ shuffle WRITE setShuffle)
    Q_PROPERTY(QVariantMap Metadata READ metadata)
    Q_PROPERTY(double Volume READ volume WRITE setVolume)
    Q_PROPERTY(qlonglong Position READ position)
    Q_PROPERTY(bool CanGoNext READ can)
    Q_PROPERTY(bool CanGoPrevious READ can)
    Q_PROPERTY(bool CanPlay READ can)
    Q_PROPERTY(bool CanPause READ can)
    Q_PROPERTY(bool CanSeek READ can)
    Q_PROPERTY(bool CanControl READ yes CONSTANT)
public:
    MprisPlayer(Backend *b, QWidget *window) : QDBusAbstractAdaptor(window), m_b(b) {
        setAutoRelaySignals(false);
        connect(b, &Backend::track_changed, this, [this] { trackChanged(); }, Qt::QueuedConnection);
        connect(b, &Backend::state_changed, this, [this] { notify(); }, Qt::QueuedConnection);
        connect(b, &Backend::settings_changed, this, [this] { notify(); }, Qt::QueuedConnection);
        trackChanged();
    }
    ~MprisPlayer() override { QFile::remove(m_art); }

    QString status() const {
        if (m_b->is_playing()) return QStringLiteral("Playing");
        return m_b->has_track() ? QStringLiteral("Paused") : QStringLiteral("Stopped");
    }
    QString loop() const {
        const int r = m_b->repeat_mode();
        return r == 1 ? QStringLiteral("Playlist") : r == 2 ? QStringLiteral("Track") : QStringLiteral("None");
    }
    void setLoop(const QString &want) {
        for (int i = 0; i < 3 && loop() != want; ++i) m_b->cycle_repeat();
    }
    double rate() const { return 1.0; }
    bool shuffle() const { return m_b->shuffle(); }
    void setShuffle(bool on) {
        if (on != m_b->shuffle()) m_b->toggle_shuffle();
    }
    QVariantMap metadata() const { return m_meta; }
    double volume() const { return m_b->muted() ? 0.0 : m_b->volume(); }
    void setVolume(double v) { m_b->set_volume(qBound(0.0, v, 1.0)); }
    qlonglong position() const { return m_b->position_ms() * 1000; }
    bool can() const { return m_b->has_track(); }
    bool yes() const { return true; }

public slots:
    void Next() { m_b->next(); }
    void Previous() { m_b->previous(); }
    void PlayPause() { m_b->toggle_play(); }
    void Play() {
        if (!m_b->is_playing()) m_b->toggle_play();
    }
    void Pause() {
        if (m_b->is_playing()) m_b->toggle_play();
    }
    void Stop() {
        Pause();
        m_b->seek(0);
    }
    void Seek(qlonglong offset) {
        m_b->seek_relative(offset / 1000);
        emit Seeked(qMax<qlonglong>(0, position() + offset));
    }
    void SetPosition(const QDBusObjectPath &track, qlonglong us) {
        if (track != m_meta.value(QStringLiteral("mpris:trackid")).value<QDBusObjectPath>() || us < 0) return;
        m_b->seek(us / 1000);
        emit Seeked(us);
    }
    void OpenUri(const QString &) {}

signals:
    void Seeked(qlonglong Position);

private:
    void trackChanged() {
        m_meta.clear();
        QFile::remove(m_art);
        m_art.clear();
        ++m_serial;
        const QString path = m_b->now_path();
        m_meta[QStringLiteral("mpris:trackid")] = QVariant::fromValue(QDBusObjectPath(
            path.isEmpty() ? QStringLiteral("/org/mpris/MediaPlayer2/TrackList/NoTrack")
                           : QStringLiteral("/org/resonance/track/%1").arg(m_serial)));
        if (!path.isEmpty()) {
            m_meta[QStringLiteral("xesam:title")] = m_b->now_title();
            m_meta[QStringLiteral("xesam:artist")] = QStringList{m_b->now_artist()};
            m_meta[QStringLiteral("xesam:album")] = m_b->now_album();
            m_meta[QStringLiteral("xesam:url")] = QUrl::fromLocalFile(path).toString();
            m_meta[QStringLiteral("mpris:length")] = qlonglong(m_b->duration_ms()) * 1000;
            const QImage art = CoverCache::image(path, 512);
            const QString file = QDir::temp().filePath(
                QStringLiteral("resonance-art-%1-%2.png").arg(QCoreApplication::applicationPid()).arg(m_serial));
            if (!art.isNull() && art.save(file, "PNG")) {
                m_art = file;
                m_meta[QStringLiteral("mpris:artUrl")] = QUrl::fromLocalFile(file).toString();
            }
        }
        notify();
    }

    // Qt does not announce property changes for adaptors, so send it here.
    void notify() {
        QVariantMap changed;
        changed[QStringLiteral("PlaybackStatus")] = status();
        changed[QStringLiteral("LoopStatus")] = loop();
        changed[QStringLiteral("Shuffle")] = shuffle();
        changed[QStringLiteral("Volume")] = volume();
        changed[QStringLiteral("Metadata")] = m_meta;
        for (const char *name : {"CanGoNext", "CanGoPrevious", "CanPlay", "CanPause", "CanSeek"})
            changed[QLatin1String(name)] = can();
        QDBusMessage m = QDBusMessage::createSignal(QStringLiteral("/org/mpris/MediaPlayer2"),
                                                    QStringLiteral("org.freedesktop.DBus.Properties"),
                                                    QStringLiteral("PropertiesChanged"));
        m << QStringLiteral("org.mpris.MediaPlayer2.Player") << changed << QStringList();
        QDBusConnection::sessionBus().send(m);
    }

    Backend *m_b;
    QVariantMap m_meta;
    QString m_art;
    int m_serial = 0;
};

inline void startMpris(Backend *b, QWidget *window) {
    QDBusConnection bus = QDBusConnection::sessionBus();
    if (!bus.isConnected()) return;
    new MprisRoot(window);
    new MprisPlayer(b, window);
    bus.registerObject(QStringLiteral("/org/mpris/MediaPlayer2"), window, QDBusConnection::ExportAdaptors);
    const QString name = QStringLiteral("org.mpris.MediaPlayer2.resonance");
    if (!bus.registerService(name))
        bus.registerService(name + QStringLiteral(".instance%1").arg(QCoreApplication::applicationPid()));
}
