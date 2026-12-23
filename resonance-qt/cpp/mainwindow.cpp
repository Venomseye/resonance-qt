#include "mainwindow.h"

#include "covers.h"
#include "delegates.h"
#include "lyricsview.h"
#include "panels.h"
#include "models.h"
#include "playerbar.h"
#include "theme.h"
#include "widgets.h"

#include <QApplication>
#include <QCloseEvent>
#include <QDialog>
#include <QDragEnterEvent>
#include <QFileDialog>
#include <QFormLayout>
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
#include <QGridLayout>
#include <QDialogButtonBox>
#include <QComboBox>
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

    m_eq.setInterval(110);
    connect(&m_eq, &QTimer::timeout, this, [this] {
        m_eqPhase += 0.09;
        TrackDelegate::setEqPhase(m_eqPhase - std::floor(m_eqPhase));
        if (m_pages->currentIndex() == 0 || m_pages->currentIndex() == 2) {
            QListView *v = m_pages->currentIndex() == 0 ? m_songsView : m_queueView;
            v->viewport()->update();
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
    m_search->setClearButtonEnabled(true);
    m_search->addAction(Icons::icon(u"system-search-symbolic"_s, Theme::fg(0.7), 16), QLineEdit::LeadingPosition);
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
    m_queueView->setItemDelegate(new TrackDelegate(TrackDelegate::Queue, this));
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
    qpl->addLayout(qhead);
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
    connect(m_lyricsPage, &LyricsView::seekRequested, this, [this](qint64 ms) { m_b->seek(ms); });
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
        if (m_pages->currentIndex() > 1) m_tabs->setCurrent(0);
        m_search->setFocus();
        m_search->selectAll();
    });
    add(QKeySequence(Qt::CTRL | Qt::Key_O), [this] { addFolder(); });
    add(QKeySequence(Qt::CTRL | Qt::Key_Q), [this] { close(); });
    add(QKeySequence(Qt::Key_F11), [this] { setImmersive(!m_immersive); });
    add(QKeySequence(Qt::Key_F5), [this] { m_b->rescan(); });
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
    case Qt::Key_Escape:
        if (m_immersive) {
            setImmersive(false);
            return;
        }
        if (m_search->hasFocus() || !m_search->text().isEmpty()) {
            m_search->clear();
            setFocus();
        }
        return;
    case Qt::Key_Delete:
        if (m_pages->currentIndex() == 2 && m_queueView->selectionModel()->isSelected(m_queueView->currentIndex())) m_b->queue_remove(m_queueView->currentIndex().row());
        return;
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
    m_queueView->verticalScrollBar()->setValue(scroll);

    const int upNext = qMax(0, m_b->queue_count() - m_b->queue_position() - 1);
    m_queueCount->setText(upNext == 1 ? tr("1 song up next") : tr("%1 songs up next").arg(upNext));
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
    if (!m_eq.isActive()) m_eq.start();
}

void MainWindow::m_tabs_setCurrent(int page) { m_tabs->setCurrent(page); }

void MainWindow::setImmersive(bool on) {
    if (on == m_immersive) return;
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
    m.addAction(Icons::icon(u"media-playback-start-symbolic"_s, Theme::fg(), 16), tr("Play"), this, [this, row] { m_b->play_song(row); });
    m.addAction(Icons::icon(u"media-skip-forward-symbolic"_s, Theme::fg(), 16), tr("Play Next"), this, [this, row] { m_b->play_song_next(row); });
    m.addAction(Icons::icon(u"view-list-symbolic"_s, Theme::fg(), 16), tr("Play After"), this, [this, row] { m_b->play_song_after(row); });
    m.addAction(Icons::icon(u"list-add-symbolic"_s, Theme::fg(), 16), tr("Add to Queue"), this, [this, row] { m_b->queue_song(row); });
    m.exec(m_songsView->viewport()->mapToGlobal(pos));
}

void MainWindow::queueContextMenu(const QPoint &pos) {
    const QModelIndex i = m_queueView->indexAt(pos);
    if (!i.isValid()) return;
    const int row = i.row();
    QMenu m(this);
    roundMenu(m);
    m.addAction(Icons::icon(u"media-playback-start-symbolic"_s, Theme::fg(), 16), tr("Play"), this, [this, row] { m_b->queue_jump(row); });
    const int playing = m_b->queue_position(), last = m_b->queue_count() - 1;
    // "Top" is the top of what is still to come: right after the playing song.
    // A played song moving down shifts the playing one up by one.
    const int top = row < playing ? playing : playing + 1;
    QAction *up = m.addAction(Icons::icon(u"go-top-symbolic"_s, Theme::fg(), 16), tr("Move to Top (Play Next)"), this,
                              [this, row, top] { m_b->queue_move(row, top); });
    up->setEnabled(row != playing && row != top);
    QAction *down = m.addAction(Icons::icon(u"go-down-symbolic"_s, Theme::fg(), 16), tr("Move to Bottom"), this,
                                [this, row, last] { m_b->queue_move(row, last); });
    down->setEnabled(row != playing && row != last);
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
    m.exec(m_albumsView->viewport()->mapToGlobal(pos));
}

void MainWindow::showMenu() {
    QMenu m(this);
    roundMenu(m);
    const QColor c = Theme::fg();
    m.addAction(Icons::icon(u"folder-open-symbolic"_s, c, 16), tr("Add Music Folder…"), this, &MainWindow::addFolder);
    m.addAction(Icons::icon(u"folder-music-symbolic"_s, c, 16), tr("Music Folders…"), this, &MainWindow::showFolders);
    m.addAction(Icons::icon(u"view-list-symbolic"_s, c, 16), tr("Rescan Library"), this, [this] { m_b->rescan(); });
    m.addSeparator();
    QAction *bal = m.addAction(tr("Balanced Shuffle"));
    bal->setCheckable(true);
    bal->setChecked(m_b->shuffle_balanced());
    connect(bal, &QAction::triggered, this, [this](bool on) { m_b->set_shuffle_balanced(on); });
    QAction *gap = m.addAction(tr("Gapless Playback"));
    gap->setCheckable(true);
    gap->setChecked(m_b->gapless());
    connect(gap, &QAction::triggered, this, [this](bool on) { m_b->set_gapless(on); });
    m.addSeparator();
    m.addAction(Icons::icon(u"resonance-info-symbolic"_s, c, 16), tr("Audio Info"), this, &MainWindow::showInfo);
    m.addAction(Icons::icon(u"preferences-system-symbolic"_s, c, 16), tr("Preferences"), this, &MainWindow::showPreferences);
    m.addAction(tr("Keyboard Shortcuts"), this, &MainWindow::showShortcuts);
    m.addAction(tr("Quit"), this, &MainWindow::close);
    m.exec(m_menuButton->mapToGlobal(QPoint(m_menuButton->width() - 180, m_menuButton->height() + 4)));
}

// ----------------------------------------------------------------- dialogs

void MainWindow::addFolder() {
    const QString dir = QFileDialog::getExistingDirectory(this, tr("Add Music Folder"));
    if (!dir.isEmpty()) m_b->add_music_folder(dir);
}

void MainWindow::showPreferences() {
    QDialog d(this);
    d.setWindowTitle(tr("Preferences"));
    d.setMinimumWidth(440);
    auto *v = new QVBoxLayout(&d);
    auto heading = [&](const QString &t) { v->addWidget(new QLabel(u"<b>%1</b>"_s.arg(t), &d)); };
    auto check = [&](const QString &t, bool on) {
        auto *c = new QCheckBox(t, &d);
        c->setChecked(on);
        v->addWidget(c);
        return c;
    };
    heading(tr("Library"));
    auto *folders = new QPushButton(tr("Music Folders…"), &d);
    v->addWidget(folders);
    connect(folders, &QPushButton::clicked, this, &MainWindow::showFolders);

    heading(tr("Playback"));
    v->addWidget(new QLabel(tr("Shuffle algorithm"), &d));
    auto *shuffle = new QComboBox(&d);
    shuffle->addItems({tr("Balanced (spreads out artists and albums)"), tr("Random")});
    shuffle->setCurrentIndex(m_b->shuffle_balanced() ? 0 : 1);
    v->addWidget(shuffle);
    connect(shuffle, &QComboBox::activated, this, [this](int i) { m_b->set_shuffle_balanced(i == 0); });
    auto *gapless = check(tr("Gapless playback"), m_b->gapless());
    connect(gapless, &QCheckBox::toggled, this, [this](bool on) { m_b->set_gapless(on); });

    heading(tr("Lyrics"));
    auto *translation = check(tr("Show translations"), m_b->show_translation());
    auto *roman = check(tr("Show romanization"), m_b->show_romanization());
    auto apply = [this, translation, roman] { m_b->set_lyrics_display(translation->isChecked(), roman->isChecked()); };
    connect(translation, &QCheckBox::toggled, this, apply);
    connect(roman, &QCheckBox::toggled, this, apply);

    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Close, &d);
    connect(buttons, &QDialogButtonBox::rejected, &d, &QDialog::reject);
    v->addWidget(buttons);
    d.exec();
}

void MainWindow::showShortcuts() {
    QDialog d(this);
    d.setWindowTitle(tr("Keyboard Shortcuts"));
    d.setMinimumWidth(380);
    auto *g = new QGridLayout(&d);
    g->setHorizontalSpacing(28);
    const std::pair<QString, QString> rows[] = {
        {u"Space"_s, tr("Play or pause")},          {u"Ctrl+← / Ctrl+→"_s, tr("Previous or next song")},
        {u"Ctrl+↑ / Ctrl+↓"_s, tr("Volume up or down")}, {u"M"_s, tr("Mute")},
        {u"Ctrl+S"_s, tr("Shuffle")},               {u"Ctrl+R"_s, tr("Repeat")},
        {u"Ctrl+F"_s, tr("Search")},                {u"Alt+1 … Alt+4"_s, tr("Switch tabs")},
        {u"Ctrl+[ / Ctrl+]"_s, tr("Adjust lyrics timing")}, {u"Delete"_s, tr("Remove from queue")},
        {u"Ctrl+O"_s, tr("Add music folder")},      {u"F5"_s, tr("Rescan library")},
        {u"F11"_s, tr("Full-screen lyrics")},        {u"Esc"_s, tr("Leave full screen")},
        {u"Ctrl+,"_s, tr("Preferences")},           {u"Ctrl+?"_s, tr("This window")},
        {u"Ctrl+Q"_s, tr("Quit")},
    };
    int r = 0;
    for (const auto &[keys, what] : rows) {
        g->addWidget(new QLabel(u"<b>%1</b>"_s.arg(keys), &d), r, 0);
        g->addWidget(new QLabel(what, &d), r++, 1);
    }
    d.exec();
}

void MainWindow::showFolders() {
    QDialog d(this);
    d.setWindowTitle(tr("Music Folders"));
    d.resize(520, 360);
    auto *l = new QVBoxLayout(&d);
    l->setContentsMargins(20, 20, 20, 20);
    auto *list = new QListWidget(&d);
    list->setStyleSheet(u"QListWidget { background: rgba(255,255,255,0.05); border-radius: 12px; padding: 6px; } QListWidget::item { padding: 8px; border-radius: 8px; }"
                        "QListWidget::item:selected { background: rgba(255,255,255,0.12); }"_s);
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
    d.setWindowTitle(tr("Audio Info"));
    d.setMinimumWidth(560);
    auto *outer = new QHBoxLayout(&d);
    outer->setContentsMargins(24, 24, 24, 24);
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
    if (e->type() == QEvent::MouseButtonPress && m_search->hasFocus() && o != m_search) {
        auto *w = qobject_cast<QWidget *>(o);
        if (w && w->window() == this) setFocus();
    }
    return QMainWindow::eventFilter(o, e);
}
