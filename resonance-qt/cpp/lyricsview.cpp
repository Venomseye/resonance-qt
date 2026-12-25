#include "lyricsview.h"

#include "theme.h"

#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMouseEvent>
#include <QScreen>
#include <QPainter>
#include <QWheelEvent>
#include <QtMath>
#include <algorithm>
#include <cstring>
#include "resonance-qt/src/bridge.cxxqt.h"

namespace {
// Values taken from the GTK renderer (resonance/src/lyrics_view.rs).
constexpr qreal kPadV = 10, kGap = 14, kTopPad = 28;
constexpr qreal kRowStep = 0.96; // wrapped rows of one lyric, relative to the font height
constexpr qreal kMaxTextW = 1200, kTopFade = 24;
constexpr qreal kMinMargin = 40, kMarginRatio = 0.06, kColumnGap = 80;
constexpr qreal kSidePad = 36, kRightPad = 64, kInactiveScale = 0.80, kUnsung = 0.42;
constexpr qreal kLift = 3, kMove = 0.85, kKick = 1.7, kStagger = 0.022, kStaggerMax = 0.16;
constexpr qreal kPanelMargin = 40; // the song panel's side margin, as in panels.h
constexpr qreal kHold = 4.0, kDotsH = 40, kHoverAlpha = 0.9;
constexpr qint64 kLeadMs = 200;

QColor withAlpha(QColor c, qreal a) {
    c.setAlphaF(qBound(0.0, a, 1.0));
    return c;
}
QColor white(qreal a) { return withAlpha(Qt::white, a); }
qreal smooth(qreal x) { return x * x * (3 - 2 * x); }

// Rises quickly while a word is sung, then settles over 450 ms.
qreal liftCurve(qreal p, qreal sinceEndMs) {
    if (p <= 0) return 0;
    if (p < 1) return smooth(qBound(0.0, p * 3, 1.0));
    return smooth(qBound(0.0, 1 - sinceEndMs / 450, 1.0));
}

// Gaussian blur of a premultiplied image, in place. `sigma` may be fractional.
void blurImage(QImage &img, qreal sigma) {
    if (sigma < 0.2) return;
    const int r = qCeil(sigma * 2.5);
    std::vector<int> k(size_t(2 * r + 1));
    qreal sum = 0;
    for (int i = -r; i <= r; ++i) sum += qExp(-i * i / (2 * sigma * sigma));
    int total = 0;
    for (int i = -r; i <= r; ++i) total += k[size_t(i + r)] = qRound(65536 * qExp(-i * i / (2 * sigma * sigma)) / sum);
    k[size_t(r)] += 65536 - total; // weights add up to exactly 1
    std::vector<uchar> src;
    auto pass = [&](uchar *px, int n, qsizetype step) {
        src.assign(size_t(n + 2 * r) * 4, 0); // transparent beyond the edges
        for (int i = 0; i < n; ++i) memcpy(&src[size_t(i + r) * 4], px + i * step, 4);
        for (int i = 0; i < n; ++i) {
            int c0 = 32768, c1 = 32768, c2 = 32768, c3 = 32768;
            const uchar *s = &src[size_t(i) * 4];
            for (int w : k) {
                c0 += w * s[0];
                c1 += w * s[1];
                c2 += w * s[2];
                c3 += w * s[3];
                s += 4;
            }
            uchar *d = px + i * step;
            d[0] = uchar(c0 >> 16);
            d[1] = uchar(c1 >> 16);
            d[2] = uchar(c2 >> 16);
            d[3] = uchar(c3 >> 16);
        }
    };
    uchar *bits = img.bits();
    const qsizetype stride = img.bytesPerLine();
    for (int y = 0; y < img.height(); ++y) pass(bits + y * stride, img.width(), 4);
    for (int x = 0; x < img.width(); ++x) pass(bits + x * 4, img.height(), stride);
}
} // namespace

qreal LyricsView::Tween::get(qreal t) const {
    if (dur <= 0 || t >= t0 + dur) return to;
    const qreal s = qBound(0.0, (t - t0) / dur, 1.0), s2 = s * s, s3 = s2 * s;
    return (2 * s3 - 3 * s2 + 1) * from + (s3 - 2 * s2 + s) * dur * v0 + (-2 * s3 + 3 * s2) * to;
}

void LyricsView::Tween::go(qreal target, qreal t, qreal delay, qreal duration) {
    const qreal cur = get(t);
    qreal speed = 0;
    if (duration > 0 && moving(t) && t >= t0) speed = qBound(-4000.0, (get(t + 0.01) - cur) / 0.01, 4000.0);
    if (delay > 0) speed = 0;
    if (qAbs(speed) < 1e-3 && duration > 0) speed = kKick * (target - cur) / duration;
    from = cur;
    to = target;
    v0 = speed;
    t0 = t + delay;
    dur = duration;
}

LyricsView::LyricsView(Backend *b, QWidget *parent) : QWidget(parent), m_b(b) {
    setMouseTracking(true);
    setFocusPolicy(Qt::NoFocus);
    m_timer.setTimerType(Qt::PreciseTimer);
    m_timer.setSingleShot(true); // each frame is scheduled from the screen's refresh rate
    connect(&m_timer, &QTimer::timeout, this, &LyricsView::tick);
    connect(&Theme::i(), &Theme::changed, this, [this] { updateTimer(); });
    m_glow = Theme::i().glow();
    m_clock.start();
    m_posClock.start();
    m_showTr = m_b->show_translation();
    m_showRo = m_b->show_romanization();
}

void LyricsView::setInset(int px) {
    if (px == m_inset) return;
    m_inset = px;
    layoutLines();
    update();
}

void LyricsView::setDisplay(bool translation, bool romanization) {
    if (m_showTr == translation && m_showRo == romanization) return;
    m_showTr = translation;
    m_showRo = romanization;
    layoutLines();
    update();
}

// ------------------------------------------------------------------- data

void LyricsView::reload() {
    m_state = m_b->lyrics_state();
    m_lines.clear();
    m_synced = false;
    m_activeIdx.clear();
    m_userOff = 0;
    m_hovered = m_anchor = m_pressLine = -1;
    m_snap = true;
    if (m_state == QLatin1String("ready")) {
        const QJsonObject root = QJsonDocument::fromJson(m_b->lyrics_json().toUtf8()).object();
        m_synced = root.value("synced").toBool();
        const QJsonArray arr = root.value("lines").toArray();
        m_lines.resize(size_t(arr.size()));
        auto readWords = [](const QJsonArray &a, std::vector<Word> &out) {
            for (const QJsonValue &v : a) {
                const QJsonArray w = v.toArray();
                out.push_back({qint64(w.at(0).toDouble()), qint64(w.at(1).toDouble()), w.at(2).toString()});
            }
        };
        for (int i = 0; i < arr.size(); ++i) {
            const QJsonObject o = arr.at(i).toObject();
            Line &l = m_lines[size_t(i)];
            l.start = qint64(o.value("s").toDouble());
            l.end = qint64(o.value("e").toDouble());
            l.alignEnd = o.value("end").toBool();
            l.instrumental = o.value("ins").toBool();
            readWords(o.value("w").toArray(), l.words);
            l.text = o.value("t").toString().trimmed();
            readWords(o.value("bg").toArray(), l.bgWords);
            l.translation = o.value("tr").toString();
            l.romanization = o.value("ro").toString();
        }
        // Duet files may put the main singer on the right-hand side, which
        // leaves almost the whole song right-aligned. Mirror it in that case.
        int sung = 0, right = 0;
        for (const Line &l : m_lines)
            if (!l.instrumental) {
                ++sung;
                right += l.alignEnd;
            }
        if (right * 2 > sung)
            for (Line &l : m_lines) l.alignEnd = !l.alignEnd;
    } else if (m_state == QLatin1String("loading")) {
        m_status = tr("Looking for lyrics…");
    }
    layoutLines();
    updateTimer();
    update();
    emit reloaded();
}

bool LyricsView::hasTranslation() const {
    return std::any_of(m_lines.begin(), m_lines.end(), [](const Line &l) { return !l.translation.isEmpty(); });
}

bool LyricsView::hasRomanization() const {
    return std::any_of(m_lines.begin(), m_lines.end(), [](const Line &l) { return !l.romanization.isEmpty(); });
}

void LyricsView::setPosition(qint64 ms, bool playing) {
    m_pos = ms;
    m_playing = playing;
    m_posClock.restart();
    if (m_visible) {
        updateTimer();
        if (!m_timer.isActive()) tick();
    }
}

qint64 LyricsView::position() const { return m_playing ? m_pos + qMin<qint64>(m_posClock.elapsed(), 120) : m_pos; }

void LyricsView::setActive(bool on) {
    m_visible = on;
    if (on) {
        m_frameClock.restart();
        m_snap = true;
        tick();
    }
    updateTimer();
    update();
}

// ----------------------------------------------------------------- layout

LyricsView::Flow LyricsView::flowWords(const std::vector<Word> &words, const QFont &f, bool end) const {
    const QFontMetricsF fm(f);
    const qreal space = fm.horizontalAdvance(QLatin1Char(' '));
    Flow out;
    std::vector<bool> brk;
    for (const Word &w : words) {
        QString t = w.text;
        while (!t.isEmpty() && t.back().isSpace()) t.chop(1);
        if (t.isEmpty()) continue;
        brk.push_back(t.size() != w.text.size());
        out.boxes.push_back({t, w.start, w.end, 0, 0, fm.horizontalAdvance(t), QImage()});
    }
    if (out.boxes.empty()) return out;
    auto adv = [&](size_t i) { return out.boxes[i].w + (brk[i] ? space : 0); };
    // Greedy wrap; break only after a space unless a row has none.
    auto wrapAt = [&](qreal maxW) {
        std::vector<std::vector<size_t>> res;
        std::vector<size_t> cur;
        qreal curW = 0;
        for (size_t i = 0; i < out.boxes.size(); ++i) {
            if (!cur.empty() && curW + out.boxes[i].w > maxW) {
                size_t split = cur.size();
                for (size_t j = cur.size(); j > 0; --j)
                    if (brk[cur[j - 1]]) { split = j; break; }
                std::vector<size_t> tail(cur.begin() + split, cur.end());
                cur.resize(split);
                res.push_back(cur);
                cur = tail;
                curW = 0;
                for (size_t k : cur) curW += adv(k);
            }
            cur.push_back(i);
            curW += adv(i);
        }
        res.push_back(cur);
        return res;
    };
    auto midWord = [&](const std::vector<std::vector<size_t>> &r) {
        int n = 0;
        for (size_t i = 0; i + 1 < r.size(); ++i) n += !r[i].empty() && !brk[r[i].back()];
        return n;
    };
    auto fits = [&](const std::vector<std::vector<size_t>> &r) {
        for (const auto &row : r) {
            qreal w = 0;
            for (size_t i : row) w += adv(i);
            if (!row.empty() && brk[row.back()]) w -= space;
            if (row.size() > 1 && w > m_textW) return false;
        }
        return true;
    };
    std::vector<std::vector<size_t>> rows = wrapAt(m_textW);
    // Balance: the narrowest width that needs no extra row and splits no
    // extra word gives rows of similar length (no lonely last word).
    if (rows.size() > 1) {
        const size_t count = rows.size();
        const int cuts = midWord(rows);
        qreal lo = 0, hi = m_textW;
        for (int step = 0; step < 12; ++step) {
            const qreal mid = (lo + hi) / 2;
            auto candidate = wrapAt(mid);
            if (candidate.size() <= count && midWord(candidate) <= cuts && fits(candidate)) {
                hi = mid;
                rows = std::move(candidate);
            } else {
                lo = mid;
            }
        }
    }
    const qreal rowH = fm.height() * kRowStep;
    for (size_t r = 0; r < rows.size(); ++r) {
        qreal rowW = 0;
        for (size_t k = 0; k < rows[r].size(); ++k)
            rowW += out.boxes[rows[r][k]].w + (brk[rows[r][k]] && k + 1 < rows[r].size() ? space : 0);
        out.w = qMax(out.w, rowW);
        qreal x = end ? qMax(0.0, m_textW - rowW) : 0;
        for (size_t i : rows[r]) {
            out.boxes[i].x = x;
            out.boxes[i].y = r * rowH;
            x += adv(i);
        }
    }
    out.h = (rows.size() - 1) * rowH + fm.height();
    out.trail = 0;
    return out;
}

void LyricsView::layoutOne(Line &l) {
    auto font_ = [&](qreal px, QFont::Weight weight) {
        QFont f = font();
        f.setPixelSize(qMax(1, qRound(px)));
        f.setWeight(weight);
        f.setHintingPreference(QFont::PreferNoHinting);
        return f;
    };
    auto make = [&](const QString &text, const QFont &f) {
        auto lay = std::make_unique<QTextLayout>(text, f);
        QTextOption o;
        o.setWrapMode(QTextOption::WrapAtWordBoundaryOrAnywhere);
        o.setAlignment(l.alignEnd ? Qt::AlignRight : Qt::AlignLeft);
        lay->setTextOption(o);
        qreal y = 0;
        auto build = [&](qreal width) {
            lay->beginLayout();
            y = 0;
            qreal bottom = 0;
            for (;;) {
                QTextLine tl = lay->createLine();
                if (!tl.isValid()) break;
                tl.setLineWidth(width);
                tl.setPosition(QPointF(l.alignEnd ? m_textW - width : 0, y));
                bottom = y + tl.height();
                y += tl.height() * kRowStep;
            }
            lay->endLayout();
            y = bottom;
        };
        // Line breaks inside a word (Japanese and Chinese may break anywhere).
        auto midWord = [&] {
            int n = 0;
            for (int i = 1; i < lay->lineCount(); ++i) {
                const int at = lay->lineAt(i).textStart();
                if (at <= 0 || at >= text.size()) continue;
                const QChar before = text.at(at - 1);
                const auto script = before.script();
                const bool anywhere = script == QChar::Script_Han || script == QChar::Script_Hiragana ||
                                      script == QChar::Script_Katakana;
                n += !anywhere && before.isLetterOrNumber() && text.at(at).isLetterOrNumber();
            }
            return n;
        };
        build(m_textW);
        if (lay->lineCount() > 1) {
            const int count = lay->lineCount(), cuts = midWord();
            qreal lo = 0, hi = m_textW;
            for (int step = 0; step < 12; ++step) {
                const qreal mid = (lo + hi) / 2;
                build(mid);
                if (lay->lineCount() <= count && midWord() <= cuts) hi = mid;
                else lo = mid;
            }
            build(hi);
        }
        for (int i = 0; i < lay->lineCount(); ++i) l.w = qMax(l.w, lay->lineAt(i).naturalTextWidth());
        return std::make_pair(std::move(lay), y);
    };
    l.main = Flow();
    l.bg = Flow();
    l.plain.reset();
    l.tr.reset();
    l.ro.reset();
    l.soft = QImage();
    l.softKey = -1;
    l.trail = 0;
    l.w = 0;
    if (l.instrumental) {
        l.h = kDotsH;
        return;
    }
    qreal y = 0;
    const QFont big = font_(m_base, QFont::ExtraBold);
    if (!l.words.empty()) {
        l.main = flowWords(l.words, big, l.alignEnd);
        y = l.main.h;
        l.w = qMax(l.w, l.main.w);
        l.trail = l.main.trail;
    } else {
        auto [lay, h] = make(l.text, big);
        l.plain = std::move(lay);
        y = h;
    }
    if (!l.bgWords.empty()) {
        Flow bg = flowWords(l.bgWords, font_(m_base * 0.6, QFont::Bold), l.alignEnd);
        if (bg.h > 0) {
            y += 4;
            l.bgY = y;
            l.w = qMax(l.w, bg.w);
            y += bg.h;
            l.trail = bg.trail;
            l.bg = std::move(bg);
        }
    }
    auto extra = [&](const QString &text, std::unique_ptr<QTextLayout> &out, qreal &at) {
        auto [lay, h] = make(text, font_(m_base * 0.52, QFont::DemiBold));
        out = std::move(lay);
        y += 6;
        at = y;
        y += h;
        l.trail = 0;
    };
    if (m_showRo && !l.romanization.isEmpty()) extra(l.romanization, l.ro, l.roY);
    if (m_showTr && !l.translation.isEmpty()) extra(l.translation, l.tr, l.trY);
    l.h = y;
}

void LyricsView::layoutLines() {
    if (m_inset > 0) {
        // Cover and lyrics form one block that grows with the window, with
        // equal margins of about 6 % on both sides.
        const qreal cover = m_inset - 2 * kPanelMargin;
        const qreal margin = qMax(kMinMargin, width() * kMarginRatio);
        m_textW = qBound(120.0, width() - 2 * margin - cover - kColumnGap, kMaxTextW);
        const qreal left = qMax(kMinMargin, (width() - cover - kColumnGap - m_textW) / 2);
        m_x0 = left + cover + kColumnGap;
    } else {
        const qreal avail = qMax(120.0, width() - kSidePad - kRightPad);
        m_textW = qMin(avail, kMaxTextW);
        m_x0 = kSidePad + (avail - m_textW) / 2;
    }
    // The type follows both directions, so a short window still shows several lines.
    m_base = qBound(26.0, qMin(m_textW / (m_inset > 0 ? 17.0 : 15.0), height() / 14.0), 72.0);
    for (Line &l : m_lines) layoutOne(l);
    m_snap = true;
    sync(m_est, true);
}

void LyricsView::resizeEvent(QResizeEvent *e) {
    QWidget::resizeEvent(e);
    layoutLines();
}

// -------------------------------------------------------------- animation

// Work out which lines are being sung; move everything when that changes.
void LyricsView::sync(qreal est, bool snap) {
    if (m_lines.empty()) return;
    if (!m_synced) {
        if (snap) retarget(true);
        return;
    }
    const qint64 pos = qint64(est) + (m_playing ? kLeadMs : 0);
    QList<int> active;
    for (qint32 i : m_b->lyrics_active_lines(pos))
        if (i >= 0 && i < int(m_lines.size())) active.append(i);
    int anchor = 0;
    if (!active.isEmpty()) anchor = active.first();
    else
        for (int i = 0; i < int(m_lines.size()) && m_lines[size_t(i)].start <= pos; ++i) anchor = i;
    if (active == m_activeIdx && anchor == m_anchor && !snap) return;
    m_activeIdx = active;
    m_anchor = anchor;
    retarget(snap);
}

void LyricsView::retarget(bool snap) {
    const int n = int(m_lines.size());
    if (n == 0) return;
    struct Style { qreal scale, alpha, blur, focus, hm; };
    std::vector<Style> st;
    std::vector<qreal> tops;
    qreal cursor = 0;
    for (int i = 0; i < n; ++i) {
        int d = -1;
        for (int a : m_activeIdx)
            if (d < 0 || qAbs(i - a) < d) d = qAbs(i - a);
        if (d < 0) d = i <= m_anchor ? m_anchor - i + 1 : i - m_anchor;
        d = qMax(1, d);
        Style s;
        if (!m_synced) s = {0.92, 0.92, 0, 0, 1};
        else if (m_activeIdx.contains(i)) s = {1, 1, 0, 1, 1};
        else if (m_lines[size_t(i)].instrumental) s = {kInactiveScale, 0, 0, 0, 0};
        // Each step away from the sung line keeps about three quarters of the brightness.
        else s = {kInactiveScale, qMax(0.10, 0.56 * qPow(0.74, d - 1)), qBound(0.0, (d - 1) * 0.9, 4.0), 0, 1};
        st.push_back(s);
        tops.push_back(cursor);
        cursor += (m_lines[size_t(i)].h + 2 * kPadV + kGap) * s.scale * s.hm;
    }
    m_contentH = cursor;
    qreal scroll = -kTopPad;
    if (m_synced && m_anchor >= 0) {
        // The middle of the current line goes to the middle of the view.
        const Line &a = m_lines[size_t(m_anchor)];
        scroll = tops[size_t(m_anchor)] + (a.h - a.trail + 2 * kPadV) * st[size_t(m_anchor)].scale * st[size_t(m_anchor)].hm / 2 - height() / 2.0;
    }
    const qreal t = now();
    for (int i = 0; i < n; ++i) {
        const qreal delay = snap ? 0 : qMin(kStagger * qAbs(i - qMax(0, m_anchor)), kStaggerMax);
        const qreal dur = snap ? 0 : kMove;
        Line &l = m_lines[size_t(i)];
        const Style &s = st[size_t(i)];
        l.y.go(tops[size_t(i)] - scroll, t, delay, dur);
        l.scale.go(s.scale, t, delay, dur);
        l.alpha.go(s.alpha, t, delay, dur);
        l.blur.go(s.blur, t, delay, dur);
        l.focus.go(s.focus, t, delay, dur);
        l.hm.go(s.hm, t, delay, dur);
    }
}

void LyricsView::updateTimer() {
    bool glowMoving = m_glow.size() != Theme::i().glow().size();
    for (int i = 0; !glowMoving && i < m_glow.size(); ++i) glowMoving = m_glow[i] != Theme::i().glow()[i];
    const bool need = m_visible && (m_playing || glowMoving || m_moving);
    if (need && !m_timer.isActive()) {
        // A fixed 16 ms timer runs at 62.5 fps and beats against a 60 Hz screen.
        // Aim at exact deadlines instead (the delays alternate 16 and 17 ms).
        const qreal period = 1000.0 / qBound(30.0, screen()->refreshRate(), 144.0);
        const qreal ms = m_clock.nsecsElapsed() / 1e6;
        m_nextFrame += period;
        if (m_nextFrame < ms || m_nextFrame > ms + period) m_nextFrame = ms + period;
        m_timer.start(qRound(m_nextFrame - ms));
    } else if (!need && m_timer.isActive()) {
        m_timer.stop();
    }
}

void LyricsView::tick() {
    const qreal dt = qBound(0.001, m_frameClock.restart() / 1000.0, 0.1);
    if (m_playing) {
        m_time += dt;
        m_pulse += dt;
    }

    // Glow color transition.
    const QList<QColor> &want = Theme::i().glow();
    if (m_glow.size() != want.size()) m_glow = want;
    const qreal k = 1 - qExp(-dt * 3.0);
    for (int i = 0; i < m_glow.size(); ++i) {
        const QColor &a = m_glow[i];
        const QColor &b = want[i];
        m_glow[i] = QColor::fromRgbF(a.redF() + (b.redF() - a.redF()) * k, a.greenF() + (b.greenF() - a.greenF()) * k,
                                     a.blueF() + (b.blueF() - a.blueF()) * k);
    }

    const qreal est = position();
    const bool snap = m_snap || qAbs(est - m_est) > 1200; // seek: jump, don't glide
    m_est = est;
    m_snap = false;
    sync(est, snap);

    const qreal t = now();
    m_moving = false;
    for (int i = 0; i < int(m_lines.size()); ++i) {
        Line &l = m_lines[size_t(i)];
        const qreal target = i == m_hovered ? 1 : 0;
        l.hover += (target - l.hover) * qMin(1.0, dt * 14);
        if (qAbs(l.hover - target) < 0.01) l.hover = target;
        m_moving |= l.hover != target || l.y.moving(t) || l.alpha.moving(t) || l.scale.moving(t) || l.focus.moving(t) ||
                    l.blur.moving(t) || l.hm.moving(t);
    }
    // Hand-scrolled offset eases back after the hold time.
    if (m_userOff != 0) {
        m_moving = true;
        if (m_synced && t > m_holdUntil) {
            m_userOff *= qExp(-dt * 5);
            if (qAbs(m_userOff) < 0.5) m_userOff = 0;
        } else if (!m_synced) {
            m_moving = false;
        }
    }
    update();
    updateTimer();
}

// ------------------------------------------------------------------ paint

void LyricsView::paintGlow(QPainter &p) {
    p.fillRect(rect(), Theme::window());
    if (m_glow.isEmpty()) return;
    // Render a tiny image and let smooth scaling do the blurring.
    const int sw = 160, sh = qMax(60, sw * height() / qMax(1, width()));
    QImage img(sw, sh, QImage::Format_ARGB32_Premultiplied);
    img.fill(Theme::window());
    QPainter g(&img);
    g.setRenderHint(QPainter::Antialiasing);
    g.setPen(Qt::NoPen);
    const int n = m_glow.size();
    for (int i = 0; i < n; ++i) {
        const qreal t = m_time * 0.35 + i * 1.9;
        const QPointF c(sw * (0.5 + 0.42 * qCos(t * 0.63 + i)), sh * (0.5 + 0.40 * qSin(t * 0.51 + i * 2.1)));
        const qreal r = sw * (0.62 + 0.1 * qSin(t * 0.4));
        QRadialGradient rg(c, r);
        rg.setColorAt(0, withAlpha(m_glow[i], 0.62));
        rg.setColorAt(0.55, withAlpha(m_glow[i], 0.24));
        rg.setColorAt(1, withAlpha(m_glow[i], 0.0));
        g.setBrush(rg);
        g.drawRect(img.rect());
    }
    // Keep text readable.
    QLinearGradient shade(0, 0, 0, sh);
    shade.setColorAt(0, QColor(18, 18, 22, 120));
    shade.setColorAt(1, QColor(18, 18, 22, 170));
    g.setBrush(shade);
    g.drawRect(img.rect());
    g.end();
    p.setRenderHint(QPainter::SmoothPixmapTransform);
    p.drawImage(rect(), img);
}

void LyricsView::paintStatus(QPainter &p) {
    // With the cover panel showing, centre in the space beside it, not in the
    // whole page (the panel would cover part of the text).
    const QRectF area = m_inset > 0 ? QRectF(m_x0, 0, m_textW, height()) : QRectF(rect()).adjusted(24, 0, -24, 0);
    const int wrap = Qt::AlignHCenter | Qt::TextWordWrap;
    QFont f = font();
    p.setPen(Theme::fg(0.85));
    if (m_state == QLatin1String("missing")) {
        const qreal mid = area.center().y();
        f.setPixelSize(28);
        f.setBold(true);
        p.setFont(f);
        p.drawText(QRectF(area.left(), mid - 70, area.width(), 50), wrap | Qt::AlignVCenter, tr("No lyrics for this song"));
        f.setPixelSize(15);
        f.setBold(false);
        p.setFont(f);
        p.setPen(Theme::dim());
        const qreal w = qMin(area.width(), 460.0);
        p.drawText(QRectF(area.center().x() - w / 2, mid - 8, w, 120), wrap | Qt::AlignTop,
                   tr("Add a .ttml, .lrc, .elrc, .srt or .txt file with the same name next to the song, or embed lyrics in its tags."));
        return;
    }
    f.setPixelSize(20);
    p.setFont(f);
    const bool loading = m_state == QLatin1String("loading");
    if (!loading) p.setPen(Theme::dim());
    p.drawText(area, wrap | Qt::AlignVCenter, loading ? tr("Looking for lyrics…") : tr("Nothing playing"));
}

void LyricsView::paintFlow(QPainter &p, Flow &flow, qreal y0, const QFont &f, qreal focus, qreal mult) {
    const QFontMetricsF fm(f);
    const qreal unsung = 1 - focus * (1 - kUnsung);
    p.setFont(f);
    for (Box &b : flow.boxes) {
        const qreal pr = m_est <= b.start ? 0 : (b.end <= b.start || m_est >= b.end) ? 1 : (m_est - b.start) / qreal(b.end - b.start);
        const qreal lift = focus > 0.05 ? liftCurve(pr, m_est - b.end) * focus : 0;
        const QPointF at(b.x, y0 + b.y - kLift * lift);
        const QPointF baseline = at + QPointF(0, fm.ascent());
        if (lift > 0.05) { // soft glow behind the word being sung
            constexpr qreal pad = 14;
            const QSizeF size(qCeil(b.w) + 2 * pad, qCeil(fm.height()) + 2 * pad);
            if (b.glow.isNull()) {
                QImage img(size.toSize(), QImage::Format_ARGB32_Premultiplied);
                img.fill(Qt::transparent);
                QPainter g(&img);
                g.setRenderHint(QPainter::TextAntialiasing);
                g.setFont(f);
                g.setPen(Qt::white);
                g.drawText(QPointF(pad, pad + fm.ascent()), b.text);
                g.end();
                blurImage(img, 3.5); // GTK uses a blur radius of 7
                b.glow = img;
            }
            const qreal before = p.opacity();
            p.setOpacity(before * 0.45 * lift * mult);
            p.drawImage(QRectF(at - QPointF(pad, pad), size), b.glow);
            p.setOpacity(before);
        } else {
            b.glow = QImage();
        }
        if (pr <= 0) p.setPen(white(unsung * mult));
        else if (pr >= 1) p.setPen(white(mult));
        else { // soft edge: letters fade up as it reaches them
            const qreal feather = qBound(10.0, b.w * 0.5, 26.0), edge = b.x + pr * (b.w + feather);
            QLinearGradient g(edge - feather, 0, edge, 0);
            g.setColorAt(0, white(mult));
            g.setColorAt(1, white(unsung * mult));
            p.setPen(QPen(QBrush(g), 1));
        }
        p.drawText(baseline, b.text);
    }
}

// A line's text, in its own coordinates (origin at the column's top left).
void LyricsView::paintContent(QPainter &p, Line &l, qreal focus) {
    auto font_ = [&](qreal px, QFont::Weight weight) {
        QFont f = font();
        f.setPixelSize(qMax(1, qRound(px)));
        f.setWeight(weight);
        f.setHintingPreference(QFont::PreferNoHinting);
        return f;
    };
    if (l.plain) {
        p.setPen(white(1));
        l.plain->draw(&p, QPointF(0, 0));
    } else {
        paintFlow(p, l.main, 0, font_(m_base, QFont::ExtraBold), focus, 1.0);
    }
    paintFlow(p, l.bg, l.bgY, font_(m_base * 0.6, QFont::Bold), focus, 0.85);
    p.setPen(white(0.72));
    if (l.ro) l.ro->draw(&p, QPointF(0, l.roY));
    if (l.tr) l.tr->draw(&p, QPointF(0, l.trY));
}

void LyricsView::paintLine(QPainter &p, Line &l, int index) {
    const qreal t = now();
    const qreal hm = l.hm.get(t), sc = l.scale.get(t), focus = l.focus.get(t);
    const qreal y = l.y.get(t) + m_userOff, blockH = (l.h + 2 * kPadV) * sc * hm;
    const qreal fromTop = qBound(0.0, y / kTopFade, 1.0);
    const qreal fromBottom = qBound(0.0, (height() - y - blockH) / qBound(40.0, height() * 0.15, 130.0), 1.0);
    const qreal fade = qMax(qMin(fromTop, fromBottom), m_userOff == 0 ? focus : 0.0);
    qreal rest = l.alpha.get(t);
    // While scrolling by hand, brighten and sharpen far lines so they can be read.
    const qreal browsing = m_synced ? qBound(0.0, qAbs(m_userOff) / 80.0, 1.0) : 0.0;
    if (rest > 0.01) rest += qMax(0.0, 0.45 - rest) * browsing;
    const qreal alpha = (rest + qMax(0.0, kHoverAlpha - rest) * l.hover) * fade;
    if (hm < 0.02 || alpha < 0.01) {
        l.rect = QRectF();
        l.soft = QImage();
        l.softKey = -1;
        return;
    }
    l.rect = QRectF(m_x0 - 20, y, m_textW + 40, blockH);

    // Soft rounded box under the line(s) being sung.
    if (0.11 * focus * fade > 0.005 && !l.instrumental) {
        p.setPen(Qt::NoPen);
        p.setBrush(white(0.11 * focus * fade));
        p.drawRoundedRect(l.rect.adjusted(0, 1.5, 0, -1.5), 18, 18);
    }

    p.save();
    const qreal ox = l.alignEnd ? m_x0 + m_textW : m_x0;
    p.translate(ox, y + kPadV * sc);
    p.scale(sc, sc);
    if (l.alignEnd) p.translate(-m_textW, 0);
    p.setOpacity(alpha);
    const qreal blur = l.blur.get(t) * (1 - l.hover) * (1 - browsing);
    // Render at the size it will be shown, so the copy is not resampled twice.
    const qreal shown = l.scale.to;
    const int key = qRound(blur * 2) * 1000 + qRound(shown * 100);
    if (l.instrumental) {
        const qreal span = qMax<qint64>(1, l.end - l.start);
        const qreal progress = qBound(0.0, (m_est - l.start) / span, 1.0);
        p.setPen(Qt::NoPen);
        for (int k = 0; k < 3; ++k) {
            const qreal lit = qBound(0.0, progress * 3 - k, 1.0);
            const qreal r = 6 * (1 + 0.18 * qSin(m_pulse * M_PI * 2 * 0.8 - k * 0.9));
            p.setBrush(white(0.34 + 0.66 * lit));
            p.drawEllipse(QPointF((l.alignEnd ? m_textW - 66 : 14) + k * 26, l.h / 2), r, r);
        }
    } else if (blur > 0.3 && focus < 0.05 && !m_activeIdx.contains(index)) {
        const QRectF area(-12, -12, m_textW + 24, l.h + 24);
        if (l.soft.isNull() || l.softKey != key) {
            const qreal dpr = devicePixelRatioF(), res = dpr * shown;
            QImage full((area.size() * res).toSize(), QImage::Format_ARGB32_Premultiplied);
            full.fill(Qt::transparent);
            QPainter q(&full);
            q.setRenderHint(QPainter::TextAntialiasing);
            q.scale(res, res);
            q.translate(12, 12);
            paintContent(q, l, 0);
            q.end();
            blurImage(full, qMin(1.6, blur * 0.4) * dpr);
            l.soft = full;
            l.softKey = key;
        }
        p.drawImage(area, l.soft);
    } else {
        l.soft = QImage();
        l.softKey = -1;
        paintContent(p, l, focus);
    }
    p.restore();
}

// Run with RES_FPS=1 to print the real frame rate and drawing cost every 5 s.
void LyricsView::paintEvent(QPaintEvent *) {
    static const bool meter = qEnvironmentVariableIsSet("RES_FPS");
    QElapsedTimer cost;
    cost.start();
    paintFrame();
    if (!meter) return;
    static QElapsedTimer window;
    static int frames = 0;
    static qreal total = 0, worst = 0;
    if (!window.isValid()) window.start();
    const qreal ms = cost.nsecsElapsed() / 1e6;
    ++frames;
    total += ms;
    worst = qMax(worst, ms);
    if (window.elapsed() >= 5000) {
        qInfo("lyrics: %.1f fps, draw avg %.1f ms, worst %.1f ms", frames * 1000.0 / window.restart(), total / frames, worst);
        frames = 0;
        total = worst = 0;
    }
}

void LyricsView::paintFrame() {
    QPainter p(this);
    p.setRenderHints(QPainter::Antialiasing | QPainter::TextAntialiasing | QPainter::SmoothPixmapTransform);
    paintGlow(p);
    if (m_lines.empty()) {
        paintStatus(p);
        return;
    }
    for (int i = 0; i < int(m_lines.size()); ++i) paintLine(p, m_lines[size_t(i)], i);
}

// ------------------------------------------------------------ interaction

int LyricsView::lineAt(const QPointF &pos) const {
    for (size_t i = 0; i < m_lines.size(); ++i)
        if (m_lines[i].rect.contains(pos) && m_lines[i].alpha.to > 0) return int(i);
    return -1;
}

void LyricsView::mouseMoveEvent(QMouseEvent *e) {
    m_hovered = lineAt(e->position());
    setCursor(m_synced && m_hovered >= 0 ? Qt::PointingHandCursor : Qt::ArrowCursor);
    m_moving = true;
    updateTimer();
}

void LyricsView::leaveEvent(QEvent *) {
    m_hovered = -1;
    m_moving = true;
    updateTimer();
}

void LyricsView::mousePressEvent(QMouseEvent *e) {
    m_pressLine = e->button() == Qt::LeftButton ? lineAt(e->position()) : -1;
    m_pressPos = e->position();
}

void LyricsView::mouseReleaseEvent(QMouseEvent *e) {
    if (m_pressLine >= 0 && m_synced && (e->position() - m_pressPos).manhattanLength() < 6 && lineAt(e->position()) == m_pressLine) {
        m_holdUntil = 0;
        emit seekRequested(m_lines[size_t(m_pressLine)].start);
    }
    m_pressLine = -1;
}

void LyricsView::wheelEvent(QWheelEvent *e) {
    const qreal delta = e->pixelDelta().y() != 0 ? e->pixelDelta().y() : e->angleDelta().y() / 120.0 * 38;
    const qreal lo = m_synced ? -m_contentH : -qMax(0.0, m_contentH - height() * 0.5);
    m_userOff = qBound(lo, m_userOff + delta, m_synced ? m_contentH : 0.0);
    m_holdUntil = now() + kHold;
    m_moving = true;
    updateTimer();
    update();
    e->accept();
}
