#include "mainwindow.h"
#include "dialogs.h"

#include "covers.h"
#include "delegates.h"
#include "lyricsview.h"
#include "panels.h"
#include "models.h"
#include "mpris.h"
#include "playerbar.h"
#include "theme.h"
#include "widgets.h"

#include <QApplication>
#include <algorithm>
#include <QCloseEvent>
#include <QDialog>
#include <QDragEnterEvent>
#include <QFileDialog>
#include <QFormLayout>
#include <QInputDialog>
#include <QMessageBox>
#include <QHBoxLayout>
#include <QJsonDocument>
#include <QJsonObject>
#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QMenu>
#include <QMimeData>
#include <QMouseEvent>
#include <QPainter>
#include <QPushButton>
#include <QScrollBar>
#include <QShortcut>
#include <QGraphicsOpacityEffect>
#include <QPropertyAnimation>
#include <QStackedWidget>
#include <QSignalBlocker>
#include <QFileInfo>
#include <QDir>
#include <QVariantAnimation>
#include <QGridLayout>
#include <QDialogButtonBox>
#include <QComboBox>
#include <QCursor>
#include <QCheckBox>
#include <QUrl>
#include <QVBoxLayout>
#include "resonance-qt/src/bridge.cxxqt.h"

using namespace Qt::StringLiterals;

// =================================================================== helpers

EmptyState::EmptyState(const QString &icon, const QString &title, const QString &text, QWidget *parent) : QWidget(parent) {
    auto *l = new QVBoxLayout(this);
    l->setAlignment(Qt::AlignCenter);
    l->setSpacing(10);
    auto *pic = new QLabel(this);
    pic->setAlignment(Qt::AlignCenter);
    pic->setPixmap(Icons::pixmap(icon, Theme::fg(0.4), 72, devicePixelRatioF()));
    m_title = new QLabel(title, this);
    m_title->setObjectName("sectionTitle");
    m_title->setAlignment(Qt::AlignCenter);
    m_text = new QLabel(text, this);
    m_text->setObjectName("dim");
    m_text->setAlignment(Qt::AlignCenter);
    m_text->setWordWrap(true);
    m_text->setMaximumWidth(420);
    l->addWidget(pic);
    l->addWidget(m_title);
    l->addWidget(m_text, 0, Qt::AlignHCenter);
}

void EmptyState::addButton(const QString &label) {
    button = new QPushButton(label, this);
    button->setObjectName("accent");
    button->setCursor(Qt::PointingHandCursor);
    layout()->addWidget(button);
    layout()->setAlignment(button, Qt::AlignHCenter);
}

void EmptyState::setText(const QString &title, const QString &text) {
    m_title->setText(title);
    m_text->setText(text);
}

// ================================================================ MainWindow

namespace {
// Without a translucent window the square corners show behind the rounded menu.
void roundMenu(QMenu &m) {
    m.setWindowFlags(m.windowFlags() | Qt::FramelessWindowHint | Qt::NoDropShadowWindowHint);
    m.setAttribute(Qt::WA_TranslucentBackground);
}
} // namespace

MainWindow::MainWindow(Backend *b, QWidget *parent) : QMainWindow(parent), m_b(b) {
    setWindowTitle(u"Resonance"_s);
    setAcceptDrops(true);
    const auto size = m_b->window_size();
    resize(qMax(360, size.value(0, 1100)), qMax(420, size.value(1, 720)));
    setMinimumSize(560, 460);

    m_songs = new SongsModel(b, this);
    m_albums = new AlbumsModel(b, this);
    m_queue = new QueueModel(b, this);
    buildUi();
    buildShortcuts();
    connectBackend();
    m_cursorTimer.setSingleShot(true);
    m_cursorTimer.setInterval(2500);
    connect(&m_cursorTimer, &QTimer::timeout, this, [this] {
        // Never over a menu or dialog, and not while the window is in the background.
        if (!m_immersive || !isActiveWindow() || QApplication::activePopupWidget() || QApplication::activeModalWidget()) return;
        if (m_cursorHidden) return;
        QApplication::setOverrideCursor(Qt::BlankCursor);
        m_cursorHidden = true;
    });
    startMpris(m_b, this);

    // ~60 fps, advanced by real elapsed time so a late tick causes no stutter.
    m_eq.setTimerType(Qt::PreciseTimer);
    m_eq.setInterval(16);
    connect(&m_eq, &QTimer::timeout, this, [this] {
        constexpr qreal cyclesPerSecond = 0.82;
        m_eqPhase += qMin<qint64>(m_eqClock.restart(), 100) / 1000.0 * cyclesPerSecond;
        m_eqPhase -= std::floor(m_eqPhase);
        TrackDelegate::setEqPhase(m_eqPhase);
        const int page = m_pages->currentIndex();
        if (page != 0 && page != 2) return;
        QListView *v = page == 0 ? m_songsView : m_queueView;
        // Repaint only the playing row, not the whole list.
        const QModelIndex top = v->indexAt(QPoint(20, 0));
        for (int row = qMax(0, top.row()); row < v->model()->rowCount(); ++row) {
            const QModelIndex i = v->model()->index(row, 0);
            const QRect r = v->visualRect(i);
            if (r.top() > v->viewport()->height()) break;
            if (i.data(PlayingRole).toBool()) v->viewport()->update(r);
        }
    });

    m_songs->reload();
    m_albums->reload();
    m_lastShuffle = m_b->shuffle();
    refreshQueue();
    onTrackChanged();
    updateEmptyStates();
    setPage(0);
    // Arrow keys moved a focus ring between controls, which then swallowed Space.
    for (QWidget *w : findChildren<QWidget *>()) w->setFocusPolicy(Qt::NoFocus);
    m_search->setFocusPolicy(Qt::ClickFocus);
    m_queueFilter->setFocusPolicy(Qt::ClickFocus);
    for (QListView *v : {m_songsView, static_cast<QListView *>(m_albumsView), m_queueView}) {
        v->setFocusPolicy(Qt::ClickFocus);
        v->installEventFilter(this);
    }
    setFocusPolicy(Qt::StrongFocus);
    setFocus();
    qApp->installEventFilter(this);
}

void MainWindow::buildUi() {
    auto *central = new QWidget(this);
    auto *root = new QVBoxLayout(central);
    root->setContentsMargins(0, 0, 0, 0);
    root->setSpacing(0);

    // --- header: tabs + menu
    auto *head = new QWidget(central);
    auto *hl = new QHBoxLayout(head);
    hl->setContentsMargins(20, 12, 20, 6);
    m_scanLabel = new QLabel(tr("Scanning…"), head);
    m_scanLabel->setObjectName("dim");
    m_scanLabel->hide();
    m_tabs = new PillTabs(head);
    m_tabs->addTab(tr("Songs"), u"audio-x-generic-symbolic"_s);
    m_tabs->addTab(tr("Albums"), u"view-grid-symbolic"_s);
    m_tabs->addTab(tr("Queue"), u"view-list-symbolic"_s);
    m_tabs->addTab(tr("Lyrics"), u"media-view-subtitles-symbolic"_s);
    m_tabs->setFixedSize(470, 44);
    m_menuButton = new IconButton(u"open-menu-symbolic"_s, 18, 40, IconButton::Plain, head);
    m_menuButton->setToolTip(tr("Menu"));
    auto *lw = new QWidget(head);
    lw->setFixedWidth(140);
    auto *lwl = new QHBoxLayout(lw);
    lwl->setContentsMargins(0, 0, 0, 0);
    lwl->addWidget(m_scanLabel);
    auto *rw = new QWidget(head);
    rw->setFixedWidth(140);
    auto *rwl = new QHBoxLayout(rw);
    rwl->setContentsMargins(0, 0, 0, 0);
    rwl->addStretch();
    rwl->addWidget(m_menuButton);
    hl->addWidget(lw);
    hl->addStretch();
    hl->addWidget(m_tabs);
    hl->addStretch();
    hl->addWidget(rw);
    root->addWidget(head);
    m_head = head;

    // --- search bar (hidden on Queue and Lyrics)
    m_searchRow = new QWidget(central);
    auto *sl = new QHBoxLayout(m_searchRow);
    sl->setContentsMargins(24, 4, 24, 8);
    m_search = new QLineEdit(m_searchRow);
    m_search->setObjectName("search");
    m_search->setPlaceholderText(tr("Search songs, artists and albums"));
    m_search->addAction(Icons::icon(u"system-search-symbolic"_s, Theme::fg(0.7), 16), QLineEdit::LeadingPosition);
    QAction *clearSearch = m_search->addAction(Icons::icon(u"window-close-symbolic"_s, Theme::fg(0.7), 16), QLineEdit::TrailingPosition);
    clearSearch->setToolTip(tr("Clear search"));
    clearSearch->setVisible(false);
    connect(clearSearch, &QAction::triggered, m_search, &QLineEdit::clear);
    connect(m_search, &QLineEdit::textChanged, clearSearch, [clearSearch](const QString &text) { clearSearch->setVisible(!text.isEmpty()); });
    m_search->setMaximumWidth(620);
    sl->addStretch();
    sl->addWidget(m_search, 1);
    sl->addStretch();
    root->addWidget(m_searchRow);

    // --- pages
    m_pages = new QStackedWidget(central);

    // Songs
    auto *songsPage = new QWidget;
    auto *spl = new QVBoxLayout(songsPage);
    spl->setContentsMargins(0, 0, 0, 0);
    spl->setSpacing(0);
    m_header = new SortHeader(m_b, songsPage);
    m_songsView = new QListView(songsPage);
    m_songsView->setModel(m_songs);
    m_songsView->setItemDelegate(new TrackDelegate(TrackDelegate::Songs, this));
    m_songsView->setUniformItemSizes(true);
    m_songsView->setMouseTracking(true);
    m_songsView->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    m_songsView->setVerticalScrollMode(QAbstractItemView::ScrollPerPixel);
    m_songsView->verticalScrollBar()->setSingleStep(36);
    m_songsView->setContextMenuPolicy(Qt::CustomContextMenu);
    m_songsView->setSelectionMode(QAbstractItemView::ExtendedSelection);
    m_songsView->setEditTriggers(QAbstractItemView::NoEditTriggers);
    m_songsView->setFrameShape(QFrame::NoFrame);
    spl->addWidget(m_header);
    spl->addWidget(m_songsView, 1);
    m_songsStack = new QStackedWidget;
    m_songsEmpty = new EmptyState(u"folder-music-symbolic"_s, tr("No Songs"), tr("Add a music folder to build your library."));
    m_songsEmpty->addButton(tr("Add Music Folder"));
    m_songsStack->addWidget(songsPage);
    m_songsStack->addWidget(m_songsEmpty);
    m_pages->addWidget(m_songsStack);

    // Albums
    m_albumsView = new AlbumView;
    m_albumsView->setModel(m_albums);
    m_albumsView->setItemDelegate(new AlbumDelegate(this));
    m_albumsView->setContextMenuPolicy(Qt::CustomContextMenu);
    m_albumsStack = new QStackedWidget;
    m_albumsEmpty = new EmptyState(u"view-grid-symbolic"_s, tr("No Albums"), tr("Albums appear here once your library has songs."));
    m_albumsStack->addWidget(m_albumsView);
    m_albumsStack->addWidget(m_albumsEmpty);
    m_pages->addWidget(m_albumsStack);

    // Queue
    auto *queuePage = new QWidget;
    auto *qpl = new QVBoxLayout(queuePage);
    qpl->setContentsMargins(0, 0, 0, 0);
    qpl->setSpacing(0);
    auto *qhead = new QHBoxLayout;
    qhead->setContentsMargins(24, 6, 24, 6);
    auto *qt = new QLabel(tr("Queue"), queuePage);
    qt->setObjectName("sectionTitle");
    m_queueCount = new QLabel(queuePage);
    m_queueCount->setObjectName("dim");
    m_queueShuffle = new IconButton(u"media-playlist-shuffle-symbolic"_s, 18, 38, IconButton::Toggle, queuePage);
    m_queueShuffle->setToolTip(tr("Shuffle"));
    auto *locate = new IconButton(u"go-top-symbolic"_s, 18, 38, IconButton::Plain, queuePage);
    locate->setToolTip(tr("Scroll to Top"));
    auto *clear = new IconButton(u"user-trash-symbolic"_s, 18, 38, IconButton::Plain, queuePage);
    clear->setToolTip(tr("Clear Queue"));
    qhead->addWidget(qt);
    qhead->addSpacing(10);
    qhead->addWidget(m_queueCount);
    qhead->addStretch();
    qhead->addWidget(m_queueShuffle);
    qhead->addWidget(locate);
    qhead->addWidget(clear);
    m_queueView = new QListView(queuePage);
    m_queueView->setModel(m_queue);
    m_queueView->setSelectionMode(QAbstractItemView::ExtendedSelection);
    m_queueDelegate = new TrackDelegate(TrackDelegate::Queue, this);
    m_queueView->setItemDelegate(m_queueDelegate);
    m_queueView->setUniformItemSizes(true);
    m_queueView->setMouseTracking(true);
    m_queueView->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    m_queueView->setVerticalScrollMode(QAbstractItemView::ScrollPerPixel);
    m_queueView->verticalScrollBar()->setSingleStep(36);
    m_queueView->setDragEnabled(true);
    m_queueView->setAcceptDrops(true);
    m_queueView->setDropIndicatorShown(true);
    m_queueView->setDragDropMode(QAbstractItemView::DragDrop);
    m_queueView->setDefaultDropAction(Qt::MoveAction);
    m_queueView->setContextMenuPolicy(Qt::CustomContextMenu);
    m_queueView->setEditTriggers(QAbstractItemView::NoEditTriggers);
    m_queueView->setFrameShape(QFrame::NoFrame);
    m_queueFilter = new QLineEdit(queuePage);
    m_queueFilter->setObjectName("search"); // same look as the library search
    m_queueFilter->setPlaceholderText(tr("Search the queue"));
    m_queueFilter->setMaximumWidth(620);
    // Our own icons: the built-in clear button comes from the system theme and looks dated.
    m_queueFilter->addAction(Icons::icon(u"system-search-symbolic"_s, Theme::fg(0.7), 16), QLineEdit::LeadingPosition);
    QAction *clearFilter = m_queueFilter->addAction(Icons::icon(u"window-close-symbolic"_s, Theme::fg(0.7), 16), QLineEdit::TrailingPosition);
    clearFilter->setVisible(false);
    connect(clearFilter, &QAction::triggered, m_queueFilter, &QLineEdit::clear);
    connect(m_queueFilter, &QLineEdit::textChanged, clearFilter, [clearFilter](const QString &text) { clearFilter->setVisible(!text.isEmpty()); });
    connect(m_queueFilter, &QLineEdit::textChanged, this, [this] {
        applyQueueFilter();
        if (m_queueFilter->text().isEmpty()) showPlayingInQueue();
        else m_queueView->scrollToTop();
    });
    connect(m_queueFilter, &QLineEdit::returnPressed, this, [this] {
        for (int r = 0; r < m_queue->rowCount(); ++r)
            if (!m_queueView->isRowHidden(r)) {
                m_b->queue_jump(r);
                return;
            }
    });
    auto *save = new IconButton(u"list-add-symbolic"_s, 18, 38, IconButton::Plain, queuePage);
    save->setToolTip(tr("Save Queue as Playlist"));
    qhead->insertWidget(qhead->indexOf(clear), save);
    connect(save, &QAbstractButton::clicked, this, [this] {
        const QString name = askPlaylistName();
        if (name.isEmpty()) return;
        if (m_b->playlist_names().contains(name) &&
            !Ui::confirm(this, tr("Replace Playlist"), tr("Replace “%1”?").arg(name), tr("Replace"), true))
            return;
        m_b->save_queue_as_playlist(name);
    });
    auto *filterRow = new QHBoxLayout;
    filterRow->setContentsMargins(24, 0, 24, 8);
    filterRow->addStretch();
    filterRow->addWidget(m_queueFilter, 100);
    filterRow->addStretch();
    qpl->addLayout(qhead);
    qpl->addLayout(filterRow);
    qpl->addWidget(m_queueView, 1);
    m_queueStack = new QStackedWidget;
    m_queueEmpty = new EmptyState(u"view-list-symbolic"_s, tr("Queue is Empty"), tr("Play a song or an album, or add songs from the library."));
    m_queueStack->addWidget(queuePage);
    m_queueStack->addWidget(m_queueEmpty);
    m_pages->addWidget(m_queueStack);

    // Lyrics
    m_lyricsPage = new LyricsPanel(m_b);
    m_pages->addWidget(m_lyricsPage);

    root->addWidget(m_pages, 1);
    m_bar = new PlayerBar(m_b, central);
    root->addWidget(m_bar);
    setCentralWidget(central);
    m_toast = new Toast(central);

    // --- wiring
    connect(m_tabs, &PillTabs::currentChanged, this, &MainWindow::setPage);
    connect(m_search, &QLineEdit::textChanged, this, [this](const QString &t) { m_b->set_search(t); });
    connect(m_menuButton, &QAbstractButton::clicked, this, &MainWindow::showMenu);
    connect(m_songsEmpty->button, &QPushButton::clicked, this, &MainWindow::addFolder);
    connect(m_songsView, &QListView::activated, this, [this](const QModelIndex &i) { m_b->play_song(i.row()); });
    connect(m_songsView, &QWidget::customContextMenuRequested, this, &MainWindow::songContextMenu);
    connect(m_albumsView, &AlbumView::playRequested, this, [this](int r) { m_b->play_album(r, false); });
    connect(m_albumsView, &QListView::activated, this, [this](const QModelIndex &i) { m_b->play_album(i.row(), false); });
    connect(m_albumsView, &QWidget::customContextMenuRequested, this, &MainWindow::albumContextMenu);
    connect(m_queueView, &QListView::activated, this, [this](const QModelIndex &i) { m_b->queue_jump(i.row()); });
    connect(m_queueView, &QWidget::customContextMenuRequested, this, &MainWindow::queueContextMenu);
    connect(m_queueShuffle, &QAbstractButton::clicked, this, [this] { m_b->toggle_shuffle(); });
    connect(locate, &QAbstractButton::clicked, this, [this] { m_queueView->scrollToTop(); });
    connect(clear, &QAbstractButton::clicked, this, [this] { m_b->queue_clear(); });
    connect(m_header, &SortHeader::sorted, this, [this] { m_songsView->scrollToTop(); });
    connect(m_bar, &PlayerBar::infoRequested, this, &MainWindow::showInfo);
    connect(m_bar, &PlayerBar::trackClicked, this, [this] { m_tabs->setCurrent(3); });
    connect(m_bar, &PlayerBar::positionSampled, m_lyricsPage, &LyricsView::setPosition);
    connect(m_lyricsPage, &LyricsView::seekRequested, this, [this](qint64 ms) {
        m_b->seek(ms);
        m_bar->refreshAfterSeek();
    });
}

void MainWindow::buildShortcuts() {
    auto add = [this](const QKeySequence &k, std::function<void()> f) {
        auto *s = new QShortcut(k, this);
        s->setContext(Qt::ApplicationShortcut);
        connect(s, &QShortcut::activated, this, std::move(f));
    };
    add(QKeySequence(Qt::CTRL | Qt::Key_Left), [this] { m_b->previous(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_Right), [this] { m_b->next(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_R), [this] { m_b->cycle_repeat(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_S), [this] { m_b->toggle_shuffle(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_F), [this] {
        if (m_pages->currentIndex() == 2) {
            m_queueFilter->setFocus();
            m_queueFilter->selectAll();
            return;
        }
        if (m_pages->currentIndex() > 1) m_tabs->setCurrent(0);
        m_search->setFocus();
        m_search->selectAll();
    });
    add(QKeySequence(Qt::CTRL | Qt::Key_O), [this] { addFolder(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_Q), [this] { close(); });
    add(QKeySequence(Qt::Key_F11), [this] { setImmersive(!m_immersive); });
    add(QKeySequence(Qt::Key_F5), [this] { m_b->rescan(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_P), [this] { showPlaylists(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_Comma), [this] { showPreferences(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_Question), [this] { showShortcuts(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_Up), [this] { m_b->set_volume(m_b->volume() + 0.05); });
    add(QKeySequence(Qt::CTRL | Qt::Key_Down), [this] { m_b->set_volume(m_b->volume() - 0.05); });
    add(QKeySequence(Qt::CTRL | Qt::Key_BracketLeft), [this] { m_b->shift_lyrics(-250, false); });
    add(QKeySequence(Qt::CTRL | Qt::Key_BracketRight), [this] { m_b->shift_lyrics(250, false); });
    for (int i = 0; i < 4; ++i) add(QKeySequence(Qt::ALT | (Qt::Key_1 + i)), [this, i] { m_tabs->setCurrent(i); });
}

void MainWindow::keyPressEvent(QKeyEvent *e) {
    // Plain keys only reach here when no text field has focus.
    switch (e->key()) {
    case Qt::Key_Space: m_b->toggle_play(); return;
    case Qt::Key_M: m_b->toggle_mute(); return;
    case Qt::Key_Left:
    case Qt::Key_Right: {
        if (e->modifiers() & (Qt::ControlModifier | Qt::AltModifier)) break;
        const qint64 step = e->modifiers() & Qt::ShiftModifier ? 30000 : 5000;
        m_b->seek_relative(e->key() == Qt::Key_Left ? -step : step);
        m_bar->refreshAfterSeek();
        return;
    }
    case Qt::Key_Escape:
        if (m_immersive) {
            setImmersive(false);
            return;
        }
        if (m_pages->currentIndex() == 2 && (m_queueFilter->hasFocus() || !m_queueFilter->text().isEmpty())) {
            m_queueFilter->clear();
            setFocus();
            return;
        }
        if (m_search->hasFocus() || !m_search->text().isEmpty()) {
            m_search->clear();
            setFocus();
        }
        return;
    case Qt::Key_Delete:
        if (m_pages->currentIndex() == 2) removeSelectedFromQueue();
        return;
    case Qt::Key_Up:
    case Qt::Key_Down: {
        // With nothing focused, the arrows step into the list on screen.
        const int page = m_pages->currentIndex();
        if (page > 2) break;
        QListView *v = page == 0 ? m_songsView : page == 1 ? static_cast<QListView *>(m_albumsView) : m_queueView;
        if (!v->isVisible() || v->model()->rowCount() == 0) break;
        setKeyboardNav(true);
        v->setFocus();
        int r = v->currentIndex().isValid() ? v->currentIndex().row() : 0;
        while (r < v->model()->rowCount() && v->isRowHidden(r)) ++r;
        if (r < v->model()->rowCount()) v->setCurrentIndex(v->model()->index(r, 0));
        return;
    }
    default: break;
    }
    QMainWindow::keyPressEvent(e);
}

void MainWindow::resizeEvent(QResizeEvent *e) {
    QMainWindow::resizeEvent(e);
    m_tabs->setFixedWidth(width() < 760 ? 380 : 470);
}

void MainWindow::closeEvent(QCloseEvent *e) {
    m_b->save_window_size(width(), height());
    m_b->shutdown();
    e->accept();
}

void MainWindow::dragEnterEvent(QDragEnterEvent *e) {
    if (e->mimeData()->hasUrls()) e->acceptProposedAction();
}

void MainWindow::dropEvent(QDropEvent *e) {
    QStringList paths;
    for (const QUrl &u : e->mimeData()->urls())
        if (u.isLocalFile()) paths << u.toLocalFile();
    openPaths(paths);
}

void MainWindow::openPaths(const QStringList &paths) {
    if (paths.isEmpty()) return;
    QStringList list = paths;
    m_b->open_paths(list);
}

// ------------------------------------------------------------------ backend

void MainWindow::connectBackend() {
    const auto q = Qt::QueuedConnection;
    // Signals are queued so handlers never run inside a Rust call.
    connect(m_b, &Backend::library_changed, this, [this] { onLibraryChanged(); }, q);
    connect(m_b, &Backend::queue_changed, this, [this] {
        refreshQueue();
        updateEmptyStates();
        // Shuffle only reorders what comes after the playing song, so bring
        // that part into view.
        if (m_lastShuffle != m_b->shuffle()) {
            m_lastShuffle = m_b->shuffle();
            showPlayingInQueue();
        }
    }, q);
    connect(m_b, &Backend::track_changed, this, [this] { onTrackChanged(); }, q);
    connect(m_b, &Backend::state_changed, this, [this] {
        m_bar->refreshState();
        m_queueShuffle->setChecked(m_b->shuffle());
        if (m_b->is_playing()) startEqTimer();
        else m_eq.stop();
        m_lyricsPage->setPosition(m_b->position_ms(), m_b->is_playing());
    }, q);
    connect(m_b, &Backend::badge_changed, this, [this] { m_bar->refreshBadge(); }, q);
    connect(m_b, &Backend::settings_changed, this, [this] {
        m_bar->refreshSettings();
        m_lyricsPage->setDisplay(m_b->show_translation(), m_b->show_romanization());
    }, q);
    connect(m_b, &Backend::lyrics_changed, this, [this] {
        m_lyricsPage->reload();
        m_lyricsPage->refreshLyricsInfo();
    }, q);
    connect(m_b, &Backend::scan_state_changed, this, [this](bool on) {
        m_scanLabel->setVisible(on);
        updateEmptyStates();
    }, q);
    connect(m_b, &Backend::message, this, [this](const QString &t) { m_toast->show(t); }, q);
    connect(m_b, &Backend::accent_changed, this, [this](const QString &a, const QString &t, const QString &g) {
        Theme::i().setAccent(a, t, g);
    }, q);
    connect(&Theme::i(), &Theme::changed, this, [] { qApp->setStyleSheet(Theme::i().styleSheet()); });
    connect(&CoverCache::i(), &CoverCache::updated, this, [this] {
        m_songsView->viewport()->update();
        m_albumsView->viewport()->update();
        m_queueView->viewport()->update();
    });
    connect(&CoverCache::i(), &CoverCache::accentPixels, this, [this](const QString &path, const QImage &img) {
        if (path != m_accentFor) return; // the song changed while decoding
        if (img.isNull()) {
            m_b->clear_cover();
            return;
        }
        QImage rgb = img.convertToFormat(QImage::Format_RGB888);
        QByteArray bytes;
        bytes.reserve(rgb.width() * rgb.height() * 3);
        for (int y = 0; y < rgb.height(); ++y) bytes.append(reinterpret_cast<const char *>(rgb.constScanLine(y)), rgb.width() * 3);
        m_b->set_cover_pixels(bytes, rgb.width(), rgb.height());
    });
}

void MainWindow::onLibraryChanged() {
    m_songs->reload();
    m_albums->reload();
    updateEmptyStates();
    m_songsView->update();
}

void MainWindow::onTrackChanged() {
    const QString path = m_b->now_path();
    m_songs->setNowPath(path);
    m_songsView->viewport()->update();
    refreshQueue();
    m_bar->refreshTrack();
    m_lyricsPage->refresh();
    m_lyricsPage->reload();
    const QString title = m_b->now_title();
    setWindowTitle(title.isEmpty() ? u"Resonance"_s : u"%1 · %2"_s.arg(title, QString(m_b->now_artist())));
    // Accent from the cover (default accent when there is none).
    m_accentFor = path;
    if (path.isEmpty()) m_b->clear_cover();
    else CoverCache::i().requestAccent(path);
    if (m_b->is_playing()) startEqTimer();
    updateEmptyStates();
    // Keep the playing song visible in the queue.
    const int pos = m_b->queue_position();
    if (pos >= 0) m_queueView->scrollTo(m_queue->index(pos), QAbstractItemView::EnsureVisible);
}

void MainWindow::refreshQueue() {
    const QModelIndex cur = m_queueView->currentIndex();
    const bool selected = cur.isValid() && m_queueView->selectionModel()->isSelected(cur);
    const QString path = selected ? cur.data(PathRole).toString() : QString();
    const int oldRow = cur.row();
    const int scroll = m_queueView->verticalScrollBar()->value();

    QList<std::pair<int, QString>> many;
    for (const QModelIndex &i : m_queueView->selectionModel()->selectedIndexes()) many.append({i.row(), i.data(PathRole).toString()});

    m_queue->reload();
    m_queueView->doItemsLayout(); // the scroll range must be current before restoring

    // Rows move on shuffle, reorder and removal: follow the song, not the row.
    m_queueView->selectionModel()->clear();
    if (selected) {
        const int n = m_queue->rowCount();
        for (int d = 0; d < n; ++d) {
            int found = -1;
            for (int row : {oldRow - d, oldRow + d})
                if (row >= 0 && row < n && m_queue->index(row).data(PathRole).toString() == path) {
                    found = row;
                    break;
                }
            if (found >= 0) {
                m_queueView->selectionModel()->setCurrentIndex(m_queue->index(found), QItemSelectionModel::ClearAndSelect);
                break;
            }
        }
    }
    // Only when every selected song is still in its row; never guess after a reorder.
    if (many.size() > 1 && std::all_of(many.cbegin(), many.cend(), [this](const auto &m) {
            return m_queue->index(m.first).data(PathRole).toString() == m.second;
        }))
        for (const auto &m : many) m_queueView->selectionModel()->select(m_queue->index(m.first), QItemSelectionModel::Select);
    m_queueView->verticalScrollBar()->setValue(scroll);

    const int upNext = qMax(0, m_b->queue_count() - m_b->queue_position() - 1);
    m_queueCount->setText(upNext == 1 ? tr("1 song up next") : tr("%1 songs up next").arg(upNext));
    applyQueueFilter();
    if (m_slideTo >= 0 && !m_slide) startSlide(); // the moved row is now in the model
}

// Hides rows that don't match. The queue itself is not changed.
void MainWindow::applyQueueFilter() {
    const QString needle = m_queueFilter->text().trimmed();
    int shown = 0;
    for (int r = 0; r < m_queue->rowCount(); ++r) {
        const QModelIndex i = m_queue->index(r);
        const bool match = needle.isEmpty() || i.data(TitleRole).toString().contains(needle, Qt::CaseInsensitive) ||
                           i.data(ArtistRole).toString().contains(needle, Qt::CaseInsensitive);
        m_queueView->setRowHidden(r, !match);
        shown += match;
    }
    // Dragging between hidden rows would drop songs in surprising places.
    m_queueView->setDragEnabled(needle.isEmpty());
    m_queueView->setAcceptDrops(needle.isEmpty());
    const QModelIndex cur = m_queueView->currentIndex();
    if (cur.isValid() && m_queueView->isRowHidden(cur.row())) m_queueView->selectionModel()->clear();
    const int upNext = qMax(0, m_b->queue_count() - m_b->queue_position() - 1);
    if (!needle.isEmpty())
        m_queueCount->setText(shown ? tr("%1 of %2 match").arg(shown).arg(m_queue->rowCount()) : tr("No matches"));
    else
        m_queueCount->setText(upNext == 1 ? tr("1 song up next") : tr("%1 songs up next").arg(upNext));
}

void MainWindow::moveQueueRow(int from, int to) {
    stopSlide();
    const QRect row = m_queueView->visualRect(m_queue->index(from));
    if (from != to && m_queueView->viewport()->rect().intersects(row)) {
        // Child of the view, not the viewport: scrolling would drag it along.
        m_ghost = new QLabel(m_queueView);
        m_ghost->setAttribute(Qt::WA_TransparentForMouseEvents);
        m_ghost->setPixmap(m_queueView->viewport()->grab(row));
        m_ghost->setGeometry(row.translated(m_queueView->viewport()->pos()));
        m_ghost->show();
        m_slideFrom = from;
        m_slideTo = to;
    }
    m_b->queue_move(from, to);
}

void MainWindow::startSlide() {
    if (!m_ghost) return;
    QScrollBar *bar = m_queueView->verticalScrollBar();
    const QRect dest = m_queueView->visualRect(m_queue->index(m_slideTo));
    const int view = m_queueView->viewport()->height(), h = dest.height();
    const int scrollFrom = bar->value();
    int scrollTo = scrollFrom;
    // "Move to Top" can land far above what is on screen: scroll up to show it.
    if (m_slideTo < m_slideFrom && dest.top() < 0)
        scrollTo = qBound(bar->minimum(), scrollFrom + dest.top() - h, bar->maximum());
    const QPoint offset = m_queueView->viewport()->pos();
    const QPoint start = m_ghost->pos();
    // A destination still off screen (the bottom) is approached from the edge.
    const int y = qBound(-h, dest.top() - (scrollTo - scrollFrom), view);
    const QPoint end = offset + QPoint(dest.left(), y);

    m_slide = new QVariantAnimation(this);
    m_slide->setStartValue(0.0);
    m_slide->setEndValue(1.0);
    m_slide->setDuration(350);
    m_slide->setEasingCurve(QEasingCurve::InOutCubic);
    connect(m_slide, &QVariantAnimation::valueChanged, this, [=, this](const QVariant &v) {
        const qreal p = v.toReal();
        m_queueDelegate->setSlide(m_slideFrom, m_slideTo, p);
        bar->setValue(qRound(scrollFrom + (scrollTo - scrollFrom) * p));
        if (m_ghost) m_ghost->move(start + (end - start) * p);
        m_queueView->viewport()->update();
    });
    connect(m_slide, &QAbstractAnimation::finished, this, [this] { stopSlide(); });
    m_queueDelegate->setSlide(m_slideFrom, m_slideTo, 0);
    m_ghost->raise();
    m_slide->start();
}

void MainWindow::stopSlide() {
    if (m_slide) {
        m_slide->disconnect(this);
        m_slide->stop();
        m_slide->deleteLater();
        m_slide = nullptr;
    }
    delete m_ghost;
    m_ghost = nullptr;
    m_slideFrom = m_slideTo = -1;
    m_queueDelegate->endSlide();
    m_queueView->viewport()->update();
}

void MainWindow::showPlayingInQueue() {
    const int pos = m_b->queue_position();
    if (pos >= 0) m_queueView->scrollTo(m_queue->index(pos), QAbstractItemView::PositionAtTop);
}

void MainWindow::updateEmptyStates() {
    const bool lib = m_b->library_size() > 0;
    const bool searching = !m_search->text().trimmed().isEmpty();
    const bool noSongs = m_b->songs_count() == 0;
    if (noSongs) {
        if (searching) m_songsEmpty->setText(tr("No Results"), tr("Nothing matches your search."));
        else m_songsEmpty->setText(tr("No Songs"), tr("Add a music folder to build your library."));
        if (m_songsEmpty->button) m_songsEmpty->button->setVisible(!lib && !searching);
    }
    m_songsStack->setCurrentIndex(noSongs ? 1 : 0);
    m_albumsStack->setCurrentIndex(m_b->albums_count() == 0 ? 1 : 0);
    m_queueStack->setCurrentIndex(m_b->queue_count() == 0 ? 1 : 0);
}

void MainWindow::startEqTimer() {
    if (m_eq.isActive()) return;
    m_eqClock.start();
    m_eq.start();
}

void MainWindow::m_tabs_setCurrent(int page) { m_tabs->setCurrent(page); }

void MainWindow::showCursorNow() {
    if (!m_cursorHidden) return;
    QApplication::restoreOverrideCursor();
    m_cursorHidden = false;
}

void MainWindow::setImmersive(bool on) {
    if (on == m_immersive) return;
    if (on) {
        m_cursorAt = QCursor::pos();
        m_cursorTimer.start();
    } else {
        m_cursorTimer.stop();
        showCursorNow();
    }
    if (on) m_tabs->setCurrent(3);
    m_immersive = on;
    m_head->setVisible(!on);
    m_bar->setVisible(!on);
    // Changing only this flag keeps a maximized window maximized afterwards.
    setWindowState(on ? windowState() | Qt::WindowFullScreen : windowState() & ~Qt::WindowFullScreen);
}

void MainWindow::setPage(int page) {
    if (page != 3) setImmersive(false);
    const bool changed = m_pages->currentIndex() != page;
    m_pages->setCurrentIndex(page);
    if (changed) {
        // Short fade-in. The effect is removed afterwards so it costs nothing while idle.
        QWidget *w = m_pages->currentWidget();
        auto *fx = new QGraphicsOpacityEffect(w);
        w->setGraphicsEffect(fx);
        auto *anim = new QPropertyAnimation(fx, "opacity", fx);
        anim->setDuration(200);
        anim->setStartValue(0.0);
        anim->setEndValue(1.0);
        connect(anim, &QPropertyAnimation::finished, w, [w] { w->setGraphicsEffect(nullptr); });
        anim->start();
    }
    m_searchRow->setVisible(page <= 1);
    m_lyricsPage->setActive(page == 3);
    if (m_tabs->current() != page) m_tabs->setCurrent(page);
    if (page == 2 && changed) showPlayingInQueue();
    if (page == 3) m_lyricsPage->setPosition(m_b->position_ms(), m_b->is_playing());
}

// ------------------------------------------------------------------- menus

void MainWindow::songContextMenu(const QPoint &pos) {
    const QModelIndex i = m_songsView->indexAt(pos);
    if (!i.isValid()) return;
    const int row = i.row();
    QMenu m(this);
    roundMenu(m);
    const QStringList picked = selectedPaths(m_songsView);
    if (picked.size() > 1 && m_songsView->selectionModel()->isSelected(i)) {
        m.addAction(tr("%1 songs selected").arg(picked.size()))->setEnabled(false);
        const std::pair<QString, QString> entries[] = {{u"media-playback-start-symbolic"_s, tr("Play")},
            {u"media-skip-forward-symbolic"_s, tr("Play Next")}, {u"view-list-symbolic"_s, tr("Play After")},
            {u"list-add-symbolic"_s, tr("Add to Queue")}};
        for (int how = 0; how < 4; ++how)
            m.addAction(Icons::icon(entries[how].first, Theme::fg(), 16), entries[how].second, this,
                        [this, picked, how] { m_b->queue_paths(picked, how); });
        addPlaylistSubmenu(m, picked);
        m.exec(m_songsView->viewport()->mapToGlobal(pos));
        return;
    }
    m.addAction(Icons::icon(u"media-playback-start-symbolic"_s, Theme::fg(), 16), tr("Play"), this, [this, row] { m_b->play_song(row); });
    m.addAction(Icons::icon(u"media-skip-forward-symbolic"_s, Theme::fg(), 16), tr("Play Next"), this, [this, row] { m_b->play_song_next(row); });
    m.addAction(Icons::icon(u"view-list-symbolic"_s, Theme::fg(), 16), tr("Play After"), this, [this, row] { m_b->play_song_after(row); });
    m.addAction(Icons::icon(u"list-add-symbolic"_s, Theme::fg(), 16), tr("Add to Queue"), this, [this, row] { m_b->queue_song(row); });
    addPlaylistSubmenu(m, {i.data(PathRole).toString()});
    m.exec(m_songsView->viewport()->mapToGlobal(pos));
}

void MainWindow::queueContextMenu(const QPoint &pos) {
    const QModelIndex i = m_queueView->indexAt(pos);
    if (!i.isValid()) return;
    const int row = i.row();
    QMenu m(this);
    roundMenu(m);
    const QStringList picked = selectedPaths(m_queueView);
    if (picked.size() > 1 && m_queueView->selectionModel()->isSelected(i)) {
        m.addAction(tr("%1 songs selected").arg(picked.size()))->setEnabled(false);
        addPlaylistSubmenu(m, picked);
        m.addAction(Icons::icon(u"user-trash-symbolic"_s, Theme::fg(), 16), tr("Remove from Queue"), this, &MainWindow::removeSelectedFromQueue);
        m.exec(m_queueView->viewport()->mapToGlobal(pos));
        return;
    }
    m.addAction(Icons::icon(u"media-playback-start-symbolic"_s, Theme::fg(), 16), tr("Play"), this, [this, row] { m_b->queue_jump(row); });
    const int playing = m_b->queue_position(), last = m_b->queue_count() - 1;
    // "Top" is the top of what is still to come: right after the playing song.
    // A played song moving down shifts the playing one up by one.
    const int top = row < playing ? playing : playing + 1;
    QAction *up = m.addAction(Icons::icon(u"go-top-symbolic"_s, Theme::fg(), 16), tr("Move to Top (Play Next)"), this,
                              [this, row, top] { moveQueueRow(row, top); });
    up->setEnabled(row != playing && row != top);
    QAction *down = m.addAction(Icons::icon(u"go-down-symbolic"_s, Theme::fg(), 16), tr("Move to Bottom"), this,
                                [this, row, last] { moveQueueRow(row, last); });
    down->setEnabled(row != playing && row != last);
    addPlaylistSubmenu(m, {i.data(PathRole).toString()});
    m.addSeparator();
    m.addAction(Icons::icon(u"user-trash-symbolic"_s, Theme::fg(), 16), tr("Remove from Queue"), this, [this, row] { m_b->queue_remove(row); });
    m.exec(m_queueView->viewport()->mapToGlobal(pos));
}

void MainWindow::albumContextMenu(const QPoint &pos) {
    const QModelIndex i = m_albumsView->indexAt(pos);
    if (!i.isValid()) return;
    const int row = i.row();
    QMenu m(this);
    roundMenu(m);
    m.addAction(Icons::icon(u"media-playback-start-symbolic"_s, Theme::fg(), 16), tr("Play Album"), this, [this, row] { m_b->play_album(row, false); });
    m.addAction(Icons::icon(u"media-playlist-shuffle-symbolic"_s, Theme::fg(), 16), tr("Shuffle Album"), this, [this, row] { m_b->play_album(row, true); });
    m.addAction(Icons::icon(u"media-skip-forward-symbolic"_s, Theme::fg(), 16), tr("Play Next"), this, [this, row] { m_b->play_album_next(row); });
    m.addAction(Icons::icon(u"view-list-symbolic"_s, Theme::fg(), 16), tr("Play After"), this, [this, row] { m_b->play_album_after(row); });
    m.addAction(Icons::icon(u"list-add-symbolic"_s, Theme::fg(), 16), tr("Add to Queue"), this, [this, row] { m_b->queue_album(row); });
    addPlaylistSubmenu(m, m_b->album_paths(row));
    m.exec(m_albumsView->viewport()->mapToGlobal(pos));
}

void MainWindow::showMenu() {
    QMenu m(this);
    roundMenu(m);
    const QColor c = Theme::fg();
    m.addAction(Icons::icon(u"folder-open-symbolic"_s, c, 16), tr("Add Music Folder…") + u"\tCtrl+O"_s, this, &MainWindow::addFolder);
    m.addAction(Icons::icon(u"folder-music-symbolic"_s, c, 16), tr("Music Folders…"), this, &MainWindow::showFolders);
    m.addAction(Icons::icon(u"view-list-symbolic"_s, c, 16), tr("Rescan Library") + u"\tF5"_s, this, [this] { m_b->rescan(); });
    addPlaylistsMenu(m);
    m.addSeparator();
    QAction *bal = m.addAction(tr("Balanced Shuffle"));
    bal->setCheckable(true);
    bal->setChecked(m_b->shuffle_balanced());
    connect(bal, &QAction::triggered, this, [this](bool on) { m_b->set_shuffle_balanced(on); });
    QAction *gap = m.addAction(tr("Gapless Playback"));
    gap->setCheckable(true);
    gap->setChecked(m_b->gapless());
    connect(gap, &QAction::triggered, this, [this](bool on) { m_b->set_gapless(on); });
    QAction *level = m.addAction(tr("Volume Levelling (ReplayGain)"));
    level->setCheckable(true);
    level->setChecked(m_b->replaygain());
    connect(level, &QAction::triggered, this, [this](bool on) { m_b->set_replaygain(on); });
    m.addSeparator();
    m.addAction(Icons::icon(u"resonance-info-symbolic"_s, c, 16), tr("Audio Info"), this, &MainWindow::showInfo);
    m.addAction(Icons::icon(u"preferences-system-symbolic"_s, c, 16), tr("Preferences") + u"\tCtrl+,"_s, this, &MainWindow::showPreferences);
    m.addAction(Icons::icon(u"view-grid-symbolic"_s, c, 16), tr("Keyboard Shortcuts") + u"\tCtrl+?"_s, this, &MainWindow::showShortcuts);
    m.addAction(Icons::icon(u"window-close-symbolic"_s, c, 16), tr("Quit") + u"\tCtrl+Q"_s, this, &MainWindow::close);
    m.exec(m_menuButton->mapToGlobal(QPoint(m_menuButton->width() - 180, m_menuButton->height() + 4)));
}

// ----------------------------------------------------------------- playlists

QString MainWindow::askPlaylistName() {
    return Ui::prompt(this, tr("New Playlist"), {}, tr("Create"));
}

void MainWindow::addPlaylistSubmenu(QMenu &menu, const QStringList &paths) {
    QMenu *sub = menu.addMenu(Icons::icon(u"folder-music-symbolic"_s, Theme::fg(), 16), tr("Add to Playlist"));
    roundMenu(*sub);
    sub->addAction(tr("New Playlist…"), this, [this, paths] {
        const QString name = askPlaylistName();
        if (!name.isEmpty()) m_b->add_paths_to_playlist(name, paths);
    });
    const QStringList names = m_b->playlist_names();
    if (!names.isEmpty()) sub->addSeparator();
    for (const QString &name : names)
        sub->addAction(QString(name).replace(u'&', u"&&"_s), this, [this, name, paths] { m_b->add_paths_to_playlist(name, paths); });
}

QStringList MainWindow::selectedPaths(const QListView *view) const {
    QModelIndexList rows = view->selectionModel()->selectedIndexes();
    std::sort(rows.begin(), rows.end()); // list order, not click order
    QStringList out;
    for (const QModelIndex &i : rows)
        if (!view->isRowHidden(i.row())) out << i.data(PathRole).toString();
    return out;
}

void MainWindow::setKeyboardNav(bool on) {
    if (on) m_navPointer = QCursor::pos();
    if (g_keyboardNav == on) return;
    g_keyboardNav = on;
    for (QListView *v : {m_songsView, static_cast<QListView *>(m_albumsView), m_queueView}) {
        if (on) v->viewport()->setCursor(Qt::BlankCursor);
        else v->viewport()->unsetCursor();
        v->viewport()->update();
    }
}

void MainWindow::removeSelectedFromQueue() {
    QList<int> rows;
    for (const QModelIndex &i : m_queueView->selectionModel()->selectedIndexes())
        if (!m_queueView->isRowHidden(i.row())) rows << i.row();
    std::sort(rows.rbegin(), rows.rend()); // from the bottom, so row numbers stay valid
    m_queueView->selectionModel()->clear();
    for (int r : rows) m_b->queue_remove(r);
}

void MainWindow::addPlaylistsMenu(QMenu &menu) {
    QMenu *all = menu.addMenu(Icons::icon(u"folder-music-symbolic"_s, Theme::fg(), 16), tr("Playlists"));
    roundMenu(*all);
    all->addAction(tr("Edit Playlists…") + u"\tCtrl+P"_s, this, &MainWindow::showPlaylists);
    QAction *save = all->addAction(tr("Save Queue as Playlist…"), this, [this] {
        const QString name = askPlaylistName();
        if (name.isEmpty()) return;
        if (m_b->playlist_names().contains(name) &&
            !Ui::confirm(this, tr("Replace Playlist"), tr("Replace “%1”?").arg(name), tr("Replace"), true))
            return;
        m_b->save_queue_as_playlist(name);
    });
    save->setEnabled(m_b->queue_count() > 0);
    const QStringList names = m_b->playlist_names();
    if (!names.isEmpty()) all->addSeparator();
    for (const QString &name : names) {
        QMenu *one = all->addMenu(QString(name).replace(u'&', u"&&"_s));
        roundMenu(*one);
        one->addAction(tr("Play"), this, [this, name] { m_b->play_playlist(name); });
        one->addAction(tr("Add to Queue"), this, [this, name] { m_b->queue_playlist(name); });
        one->addAction(tr("Delete…"), this, [this, name] {
            if (Ui::confirm(this, tr("Delete Playlist"), tr("Delete “%1”?").arg(name), tr("Delete"), true))
                m_b->delete_playlist(name);
        });
    }
}

// ----------------------------------------------------------------- dialogs

void MainWindow::addFolder() {
    const QString dir = QFileDialog::getExistingDirectory(this, tr("Add Music Folder"));
    if (!dir.isEmpty()) m_b->add_music_folder(dir);
}

void MainWindow::showPreferences() {
    QDialog d(this);
    d.setMinimumWidth(500);
    QVBoxLayout *v = Ui::page(d, tr("Preferences"));
    auto toggle = [&](QVBoxLayout *c, const QString &title, const QString &hint, bool on) {
        auto *sw = new Switch(on, &d);
        sw->setAccessibleName(title);
        Ui::row(c, title, hint, sw);
        return sw;
    };

    QVBoxLayout *library = Ui::card(v, tr("Library"));
    auto *folders = new QPushButton(tr("Manage…"), &d);
    folders->setAutoDefault(false);
    Ui::row(library, tr("Music folders"), tr("Where your songs are found"), folders);
    connect(folders, &QPushButton::clicked, this, &MainWindow::showFolders);

    QVBoxLayout *playback = Ui::card(v, tr("Playback"));
    auto *segments = new QWidget(&d);
    auto *h = new QHBoxLayout(segments);
    h->setContentsMargins(0, 0, 0, 0);
    h->setSpacing(4);
    for (bool balanced : {true, false}) {
        auto *seg = new QPushButton(balanced ? tr("Balanced") : tr("Random"), segments);
        seg->setObjectName("segment");
        seg->setCheckable(true);
        seg->setAutoExclusive(true);
        seg->setAutoDefault(false);
        seg->setChecked(m_b->shuffle_balanced() == balanced);
        connect(seg, &QPushButton::clicked, this, [this, balanced] { m_b->set_shuffle_balanced(balanced); });
        h->addWidget(seg);
    }
    Ui::row(playback, tr("Shuffle"), tr("Balanced spreads out artists and albums"), segments);
    connect(toggle(playback, tr("Gapless playback"), tr("No silence between tracks"), m_b->gapless()), &QAbstractButton::toggled, this,
            [this](bool on) { m_b->set_gapless(on); });
    connect(toggle(playback, tr("Volume levelling"), tr("Uses ReplayGain tags"), m_b->replaygain()), &QAbstractButton::toggled, this,
            [this](bool on) { m_b->set_replaygain(on); });

    QVBoxLayout *lyrics = Ui::card(v, tr("Lyrics"));
    Switch *translation = toggle(lyrics, tr("Translations"), tr("Shown under each line, if the file has them"), m_b->show_translation());
    Switch *roman = toggle(lyrics, tr("Romanization"), tr("Latin-letter reading, if the file has it"), m_b->show_romanization());
    auto apply = [this, translation, roman] { m_b->set_lyrics_display(translation->isChecked(), roman->isChecked()); };
    connect(translation, &QAbstractButton::toggled, this, apply);
    connect(roman, &QAbstractButton::toggled, this, apply);

    Ui::footer(d, v, tr("Done"), false)->setFocus();
    d.exec();
}

void MainWindow::showPlaylists() {
    if (QApplication::activeModalWidget()) return;
    QDialog d(this);
    d.resize(820, 540);
    QVBoxLayout *top = Ui::page(d, tr("Playlists"));
    auto *root = new QHBoxLayout;
    top->addLayout(root, 1);
    auto *left = new QVBoxLayout, *right = new QVBoxLayout;
    auto *names = new QListWidget(&d);
    auto *songs = new QListWidget(&d);
    songs->setDragDropMode(QAbstractItemView::InternalMove);
    songs->setSelectionMode(QAbstractItemView::ExtendedSelection);
    auto button = [&](const QString &text, QBoxLayout *row) {
        auto *b = new QPushButton(text, &d);
        b->setAutoDefault(false);
        row->addWidget(b);
        return b;
    };
    auto *leftButtons = new QHBoxLayout, *rightButtons = new QHBoxLayout;
    auto *create = button(tr("New"), leftButtons);
    auto *rename = button(tr("Rename"), leftButtons);
    auto *erase = button(tr("Delete"), leftButtons);
    auto *add = button(tr("Add Songs…"), rightButtons);
    auto *remove = button(tr("Remove"), rightButtons);
    rightButtons->addStretch();
    auto *queue = button(tr("Add to Queue"), rightButtons);
    auto *play = button(tr("Play"), rightButtons);
    play->setObjectName("accent");
    auto *hint = new QLabel(tr("Drag songs to reorder. Changes are saved automatically."), &d);
    hint->setObjectName("dim");
    left->addWidget(names);
    left->addLayout(leftButtons);
    right->addWidget(hint);
    right->addWidget(songs);
    right->addLayout(rightButtons);
    root->addLayout(left, 2);
    root->addLayout(right, 5);

    QString open;      // playlist shown on the right
    QStringList saved; // its contents on disk
    auto current = [&] {
        QStringList out;
        for (int i = 0; i < songs->count(); ++i) out << songs->item(i)->data(Qt::UserRole).toString();
        return out;
    };
    auto flush = [&] {
        if (open.isEmpty() || current() == saved) return;
        if (m_b->playlist_write(open, current())) saved = current();
    };
    auto append = [&](const QString &label, const QString &path) {
        auto *item = new QListWidgetItem(label, songs);
        item->setData(Qt::UserRole, path);
    };
    auto load = [&] {
        songs->clear();
        open = names->currentItem() ? names->currentItem()->text() : QString();
        saved = open.isEmpty() ? QStringList() : m_b->playlist_paths(open);
        const QStringList labels = open.isEmpty() ? QStringList() : m_b->playlist_labels(open);
        for (int i = 0; i < saved.size(); ++i) append(labels.value(i), saved[i]);
        for (QPushButton *b : {rename, erase, add, remove, queue, play}) b->setEnabled(!open.isEmpty());
        hint->setText(open.isEmpty() ? tr("No playlists yet. Press New to make one.")
                                     : tr("Drag songs to reorder. Changes are saved automatically."));
    };
    auto refill = [&](const QString &select) {
        const QSignalBlocker block(names);
        names->clear();
        names->addItems(m_b->playlist_names());
        const auto found = names->findItems(select, Qt::MatchExactly);
        if (!found.isEmpty()) names->setCurrentItem(found.first());
        else if (names->count()) names->setCurrentRow(0);
        load();
    };
    connect(names, &QListWidget::currentItemChanged, &d, [&] {
        flush();
        load();
    });
    connect(songs->model(), &QAbstractItemModel::rowsMoved, &d, [&] { flush(); }, Qt::QueuedConnection);
    connect(create, &QPushButton::clicked, &d, [&] {
        const QString name = askPlaylistName();
        if (name.isEmpty()) return;
        flush();
        // An existing playlist is opened, never emptied.
        if (!m_b->playlist_names().contains(name) && !m_b->playlist_write(name, {})) return;
        refill(name);
    });
    connect(rename, &QPushButton::clicked, &d, [&] {
        flush();
        const QString name = Ui::prompt(&d, tr("Rename Playlist"), open, tr("Rename"));
        if (!name.isEmpty() && name != open && m_b->rename_playlist(open, name)) refill(name);
    });
    connect(erase, &QPushButton::clicked, &d, [&] {
        if (!Ui::confirm(&d, tr("Delete Playlist"), tr("Delete “%1”?").arg(open), tr("Delete"), true)) return;
        m_b->delete_playlist(open);
        open.clear();
        refill({});
    });
    connect(add, &QPushButton::clicked, &d, [&] {
        const QStringList files = QFileDialog::getOpenFileNames(
            &d, tr("Add Songs"), QDir::homePath(),
            tr("Audio files (*.flac *.mp3 *.m4a *.ogg *.opus *.wav *.aac *.aiff *.wv *.ape);;All files (*)"));
        const QStringList have = current();
        for (const QString &f : files)
            if (!have.contains(f)) append(QFileInfo(f).completeBaseName(), f);
        flush();
        load(); // show titles and artists
    });
    auto removeSelected = [&] {
        qDeleteAll(songs->selectedItems());
        flush();
    };
    connect(remove, &QPushButton::clicked, &d, removeSelected);
    auto *del = new QShortcut(QKeySequence(Qt::Key_Delete), songs);
    del->setContext(Qt::WidgetShortcut);
    connect(del, &QShortcut::activated, &d, removeSelected);
    connect(play, &QPushButton::clicked, &d, [&] {
        flush();
        m_b->play_playlist(open);
    });
    connect(queue, &QPushButton::clicked, &d, [&] {
        flush();
        m_b->queue_playlist(open);
    });
    refill({});
    d.exec();
    flush();
}

void MainWindow::showShortcuts() {
    QDialog d(this);
    d.setMinimumWidth(420);
    QVBoxLayout *v = Ui::page(d, tr("Keyboard Shortcuts"));
    auto *g = new QGridLayout;
    v->addLayout(g);
    g->setVerticalSpacing(7);
    g->setHorizontalSpacing(28);
    const std::pair<QString, QString> rows[] = {
        {u"Space"_s, tr("Play or pause")},          {u"Ctrl+← / Ctrl+→"_s, tr("Previous or next song")},
        {u"← / →"_s, tr("Skip 5 seconds")},          {u"Shift+← / Shift+→"_s, tr("Skip 30 seconds")},
        {u"Ctrl+↑ / Ctrl+↓"_s, tr("Volume up or down")}, {u"M"_s, tr("Mute")},
        {u"Ctrl+S"_s, tr("Shuffle")},               {u"Ctrl+R"_s, tr("Repeat")},
        {u"Ctrl+F"_s, tr("Search")},                {u"Alt+1 … Alt+4"_s, tr("Switch tabs")},
        {u"Ctrl+[ / Ctrl+]"_s, tr("Adjust lyrics timing")}, {u"Delete"_s, tr("Remove from queue")},
        {u"Ctrl+O"_s, tr("Add music folder")},      {u"F5"_s, tr("Rescan library")},
        {u"F11"_s, tr("Full-screen lyrics")},        {u"Esc"_s, tr("Leave full screen")},
        {u"Ctrl+,"_s, tr("Preferences")},           {u"Ctrl+?"_s, tr("This window")},
        {u"Ctrl+Q"_s, tr("Quit")},                  {u"Ctrl+P"_s, tr("Edit playlists")},
        {u"↑ ↓  Enter"_s, tr("Browse and play")},      {u"Shift / Ctrl+click"_s, tr("Select several")},
    };
    const int perColumn = (int(std::size(rows)) + 1) / 2;
    int n = 0;
    for (const auto &[keys, what] : rows) {
        auto *cap = new QLabel(keys, &d);
        cap->setObjectName("key");
        const int column = n / perColumn * 3; // keys, meaning, gap
        g->addWidget(cap, n % perColumn, column, Qt::AlignLeft);
        g->addWidget(new QLabel(what, &d), n % perColumn, column + 1);
        ++n;
    }
    g->setColumnMinimumWidth(2, 16);
    Ui::footer(d, v, tr("Done"), false);
    d.exec();
}

void MainWindow::showFolders() {
    QDialog d(this);
    d.resize(520, 380);
    QVBoxLayout *l = Ui::page(d, tr("Music Folders"));
    auto *list = new QListWidget(&d);
    for (const QString &f : m_b->music_folders()) list->addItem(f);
    auto *row = new QHBoxLayout;
    auto *add = new QPushButton(Icons::icon(u"list-add-symbolic"_s, Theme::fg(), 16), tr("Add"), &d);
    auto *rem = new QPushButton(Icons::icon(u"list-remove-symbolic"_s, Theme::fg(), 16), tr("Remove"), &d);
    auto *done = new QPushButton(tr("Done"), &d);
    done->setObjectName("accent");
    row->addWidget(add);
    row->addWidget(rem);
    row->addStretch();
    row->addWidget(done);
    l->addWidget(list, 1);
    l->addLayout(row);
    connect(add, &QPushButton::clicked, &d, [&] {
        const QString dir = QFileDialog::getExistingDirectory(&d, tr("Add Music Folder"));
        if (dir.isEmpty()) return;
        m_b->add_music_folder(dir);
        list->clear();
        for (const QString &f : m_b->music_folders()) list->addItem(f);
    });
    connect(rem, &QPushButton::clicked, &d, [&] {
        if (!list->currentItem()) return;
        m_b->remove_music_folder(list->currentItem()->text());
        list->clear();
        for (const QString &f : m_b->music_folders()) list->addItem(f);
    });
    connect(done, &QPushButton::clicked, &d, &QDialog::accept);
    d.exec();
}

void MainWindow::showInfo() {
    if (!m_b->has_track()) {
        m_toast->show(tr("Nothing is playing"));
        return;
    }
    const QJsonObject o = QJsonDocument::fromJson(m_b->audio_info_json().toUtf8()).object();
    QDialog d(this);
    d.setMinimumWidth(580);
    QVBoxLayout *top = Ui::page(d, tr("Audio Info"));
    auto *outer = new QHBoxLayout;
    top->addLayout(outer);
    outer->setSpacing(24);
    auto *cover = new QLabel(&d);
    const qreal dpr = d.devicePixelRatioF();
    QPixmap pm = CoverCache::i().get(m_b->now_path(), 180, dpr);
    cover->setPixmap(pm.isNull() ? CoverCache::i().placeholder(180, dpr) : pm);
    // The first request only starts the decode, so swap the art in when it is ready.
    const QString path = m_b->now_path();
    connect(&CoverCache::i(), &CoverCache::updated, &d, [cover, path, dpr] {
        const QPixmap art = CoverCache::i().get(path, 180, dpr);
        if (!art.isNull()) cover->setPixmap(art);
    });
    cover->setFixedSize(180, 180);
    auto *form = new QFormLayout;
    form->setLabelAlignment(Qt::AlignRight);
    form->setHorizontalSpacing(18);
    form->setVerticalSpacing(7);
    const QStringList keys = {u"Title"_s, u"Artist"_s, u"Album"_s, u"Year"_s, u"Format"_s, u"Quality"_s, u"Bitrate"_s, u"Sample rate"_s,
                              u"Bit depth"_s, u"Channels"_s, u"Duration"_s, u"Size"_s, u"File"_s, u"Path"_s};
    for (const QString &k : keys) {
        const QString v = o.value(k).toString();
        if (v.isEmpty()) continue;
        auto *key = new QLabel(k, &d);
        key->setObjectName("dim");
        auto *val = new QLabel(v, &d);
        val->setTextInteractionFlags(Qt::TextSelectableByMouse);
        val->setWordWrap(true);
        val->setMaximumWidth(380);
        form->addRow(key, val);
    }
    auto *right = new QVBoxLayout;
    right->addLayout(form);
    right->addStretch();
    auto *close = new QPushButton(tr("Close"), &d);
    close->setObjectName("accent");
    connect(close, &QPushButton::clicked, &d, &QDialog::accept);
    right->addWidget(close, 0, Qt::AlignRight);
    auto *left = new QVBoxLayout;
    left->addWidget(cover);
    left->addStretch();
    outer->addLayout(left);
    outer->addLayout(right, 1);
    d.exec();
}


bool MainWindow::eventFilter(QObject *o, QEvent *e) {
    // The pointer comes back only when the mouse is really used again. Scrolling
    // under a still pointer can report a move, so positions are compared.
    if (g_keyboardNav && (e->type() == QEvent::MouseButtonPress || e->type() == QEvent::Wheel ||
                          (e->type() == QEvent::MouseMove && QCursor::pos() != m_navPointer)))
        setKeyboardNav(false);
    // A focused list would otherwise take Space and M for itself.
    if (e->type() == QEvent::KeyPress && (o == m_songsView || o == m_albumsView || o == m_queueView)) {
        auto *k = static_cast<QKeyEvent *>(e);
        // Songs and Queue are single columns, so left and right seek there too.
        // Albums is a grid and needs them to move between covers.
        if (o != m_albumsView && (k->key() == Qt::Key_Left || k->key() == Qt::Key_Right) &&
            !(k->modifiers() & (Qt::ControlModifier | Qt::AltModifier))) {
            keyPressEvent(k);
            return true;
        }
        switch (k->key()) {
        case Qt::Key_Up: case Qt::Key_Down: case Qt::Key_Left: case Qt::Key_Right:
        case Qt::Key_PageUp: case Qt::Key_PageDown: case Qt::Key_Home: case Qt::Key_End:
            if (!(k->modifiers() & (Qt::ControlModifier | Qt::AltModifier))) setKeyboardNav(true);
            break;
        default: break;
        }
        const bool plain = !(k->modifiers() & (Qt::ControlModifier | Qt::AltModifier));
        if (plain && (k->key() == Qt::Key_Space || k->key() == Qt::Key_M || k->key() == Qt::Key_Delete || k->key() == Qt::Key_Escape)) {
            keyPressEvent(k);
            return true;
        }
    }
    if (m_immersive) {
        const auto type = e->type();
        // Hiding the pointer can itself report a "move", so compare positions.
        const bool moved = type == QEvent::MouseMove && QCursor::pos() != m_cursorAt;
        if (moved || type == QEvent::MouseButtonPress || type == QEvent::Wheel) {
            m_cursorAt = QCursor::pos();
            showCursorNow();
            m_cursorTimer.start();
        } else if (type == QEvent::WindowDeactivate && o == this) {
            showCursorNow();
        } else if (type == QEvent::WindowActivate && o == this) {
            m_cursorTimer.start();
        }
    }
    if (o == m_queueView->viewport() && (e->type() == QEvent::MouseButtonPress || e->type() == QEvent::MouseButtonRelease ||
                                         e->type() == QEvent::MouseButtonDblClick)) {
        auto *me = static_cast<QMouseEvent *>(e);
        const QPoint at = me->position().toPoint();
        const QModelIndex i = m_queueView->indexAt(at);
        if (me->button() == Qt::LeftButton && i.isValid() && TrackDelegate::menuRect(m_queueView->visualRect(i)).contains(at)) {
            if (e->type() == QEvent::MouseButtonRelease)
                QTimer::singleShot(0, this, [this, at] { queueContextMenu(at); });
            return true;
        }
    }
    // Clicking elsewhere leaves the search box, so shortcuts work again.
    if (e->type() == QEvent::MouseButtonPress && ((m_search->hasFocus() && o != m_search) ||
                                                  (m_queueFilter->hasFocus() && o != m_queueFilter))) {
        auto *w = qobject_cast<QWidget *>(o);
        if (w && w->window() == this) setFocus();
    }
    return QMainWindow::eventFilter(o, e);
}
