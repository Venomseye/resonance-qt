// Main window: tabs, search, the four pages and the player bar.
#pragma once
#include <QMainWindow>
#include <QSet>
#include <QElapsedTimer>
#include <QTimer>

class Backend;
class TrackDelegate;
class QVariantAnimation;
class QMenu;
class PillTabs;
class QStackedWidget;
class QLineEdit;
class QListView;
class QLabel;
class QPushButton;
class IconButton;
class PlayerBar;
class LyricsView;
class LyricsPanel;
class SongsModel;
class AlbumsModel;
class QueueModel;
class SortHeader;
class AlbumView;
class Toast;

/// Centered icon + message (+ optional button) shown when a list is empty.
class EmptyState : public QWidget {
    Q_OBJECT
public:
    EmptyState(const QString &icon, const QString &title, const QString &text, QWidget *parent = nullptr);
    QPushButton *button = nullptr;
    void addButton(const QString &label);
    void setText(const QString &title, const QString &text);

private:
    QLabel *m_title, *m_text;
};

class MainWindow : public QMainWindow {
    Q_OBJECT
public:
    explicit MainWindow(Backend *b, QWidget *parent = nullptr);
    void openPaths(const QStringList &paths);
    void showPage(int page) { m_tabs_setCurrent(page); }

protected:
    void closeEvent(QCloseEvent *) override;
    void keyPressEvent(QKeyEvent *) override;
    bool eventFilter(QObject *o, QEvent *e) override;
    void dragEnterEvent(QDragEnterEvent *) override;
    void dropEvent(QDropEvent *) override;
    void resizeEvent(QResizeEvent *) override;

private:
    void m_tabs_setCurrent(int page);
    void buildUi();
    void buildShortcuts();
    void connectBackend();
    void setPage(int page);
    /// Full-screen lyrics: no tabs, no player bar.
    void setImmersive(bool on);
    void onTrackChanged();
    void onLibraryChanged();
    void updateEmptyStates();
    void addPlaylistSubmenu(QMenu &menu, const QStringList &paths);
    QStringList selectedPaths(const QListView *view) const;
    void removeSelectedFromQueue();
    void setKeyboardNav(bool on);
    QPoint m_navPointer;
    void addPlaylistsMenu(QMenu &menu);
    QString askPlaylistName();
    /// Reload the queue without losing the scroll position or selected song.
    void refreshQueue();
    /// Move a queue row and show it travelling to its new place.
    void moveQueueRow(int from, int to);
    void startSlide();
    void stopSlide();
    void showPlayingInQueue();
    void showInfo();
    void showFolders();
    void addFolder();
    void showMenu();
    void songContextMenu(const QPoint &pos);
    void showPreferences();
    void showShortcuts();
    void showPlaylists();
    void applyQueueFilter();
    QLineEdit *m_queueFilter = nullptr;
    void queueContextMenu(const QPoint &pos);
    void albumContextMenu(const QPoint &pos);
    void startEqTimer();

    Backend *m_b;
    PillTabs *m_tabs;
    QWidget *m_head = nullptr;
    bool m_immersive = false;
    void showCursorNow();
    QTimer m_cursorTimer;
    QPoint m_cursorAt;
    bool m_cursorHidden = false;
    QStackedWidget *m_pages;
    QLineEdit *m_search;
    QLabel *m_scanLabel;
    IconButton *m_menuButton;
    QWidget *m_searchRow;
    PlayerBar *m_bar;
    Toast *m_toast;

    SongsModel *m_songs;
    AlbumsModel *m_albums;
    QueueModel *m_queue;
    QListView *m_songsView, *m_queueView;
    AlbumView *m_albumsView;
    SortHeader *m_header;
    QStackedWidget *m_songsStack, *m_albumsStack, *m_queueStack;
    EmptyState *m_songsEmpty, *m_albumsEmpty, *m_queueEmpty;
    LyricsPanel *m_lyricsPage;
    QLabel *m_queueCount;
    IconButton *m_queueShuffle;
    QTimer m_eq;
    QElapsedTimer m_eqClock;
    qreal m_eqPhase = 0;
    QString m_accentFor;
    bool m_lastShuffle = false;
    TrackDelegate *m_queueDelegate = nullptr;
    QLabel *m_ghost = nullptr; // picture of the row being moved
    QVariantAnimation *m_slide = nullptr;
    int m_slideFrom = -1, m_slideTo = -1;
};
