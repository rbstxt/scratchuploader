//! The download / upload queue in the bottom-right corner: a small pill while collapsed, a card
//! listing every job with its progress and a cancel button while open. It floats over the list,
//! so everything else in the window stays usable while transfers run.

use rune::{Color, Cursor, El, ScrollSpec, TextStyle, Tx, col, el, row, text};
use rune_kit::{ScrollBar, ScrollBarStyle};

use super::widgets;
use crate::app::{Job, JobKind, JobStatus, State};
use crate::i18n::{t, tf};
use crate::icons as ic;
use crate::model::Lang;
use crate::theme::{DESCRIPTION, Paint, STRONG};

const CARD_W: f32 = 344.0;

/// `now_ms` is the wall clock this frame was built at, for the rate-limit countdown.
pub fn jobs_view(s: &State, p: Paint, lang: Lang, now_ms: i64) -> El {
    let body = if s.jobs_open {
        card(s, p, lang, now_ms)
    } else {
        pill(s, p, lang)
    };
    col()
        .key("jobs-layer")
        .pin(None, None, Some(20.0), Some(44.0))
        .child(body)
}

fn floating(mut e: El, p: Paint) -> El {
    for shadow in &p.k.elevation.floating {
        e = e.box_shadow(*shadow);
    }
    e.radius(p.k.radius.lg)
        .fill(p.k.c.surface_base)
        .border(p.hair, p.k.c.border_muted)
}

fn summary_line(s: &State, lang: Lang) -> String {
    let running = s.jobs.iter().filter(|j| j.status.is_started()).count();
    let waiting = s
        .jobs
        .iter()
        .filter(|j| j.status == JobStatus::Queued)
        .count();
    if running == 0 && waiting == 0 {
        return t(lang, "jobs.all_done").to_string();
    }
    let mut out = tf(lang, "jobs.running_count", &[("n", &running.to_string())]);
    if waiting > 0 {
        out.push_str(" · ");
        out.push_str(&tf(
            lang,
            "jobs.waiting_count",
            &[("n", &waiting.to_string())],
        ));
    }
    out
}

fn pill(s: &State, p: Paint, lang: Lang) -> El {
    let active = s.jobs_active_count() > 0;
    let (icon, color) = if active {
        (ic::DOWNLOAD, p.text())
    } else {
        (ic::CHECK, p.success())
    };
    let mut e = row()
        .key("jobs-pill")
        .role("button")
        .label(t(lang, "jobs.expand"))
        .h(36.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(p.k.c.hover)
        .on_press(|s: &mut State, tx: &mut Tx| s.toggle_jobs_panel(tx))
        .child(rune::icon(icon, 15.0).color(color))
        .child(
            text(summary_line(s, lang))
                .font(TextStyle::new(12.5, 500.0))
                .color(p.text()),
        );
    if let Some(ratio) = overall_ratio(s) {
        e = e.child(el().w(56.0).child(bar(p, ratio)));
    }
    floating(
        e.child(rune::icon(ic::CHEVRON_UP, 13.0).color(p.muted())),
        p,
    )
}

/// Progress across everything still running, for the collapsed pill.
fn overall_ratio(s: &State) -> Option<f32> {
    let (mut done, mut total) = (0usize, 0usize);
    for j in s.jobs.iter().filter(|j| j.status.is_started()) {
        done += j.done.min(j.total);
        total += j.total;
    }
    (total > 0).then(|| done as f32 / total as f32)
}

fn card(s: &State, p: Paint, lang: Lang, now_ms: i64) -> El {
    let has_finished = s.jobs.iter().any(|j| !j.status.is_active());
    let mut header = row()
        .key("jobs-header")
        .w_full()
        .h(40.0)
        .pl(14.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .child(
            text(t(lang, "jobs.title").to_string())
                .font(STRONG)
                .color(p.text()),
        )
        .child(
            text(summary_line(s, lang))
                .font(DESCRIPTION)
                .color(p.muted())
                .grow(1.0)
                .shrink()
                .truncate(),
        );
    if has_finished {
        header = header.child(widgets::quiet_button(
            p,
            "jobs-clear",
            t(lang, "jobs.clear"),
            |s: &mut State, tx: &mut Tx| s.clear_finished_jobs(tx),
        ));
    }
    header = header.child(widgets::icon_button_ghost(
        p,
        "jobs-collapse",
        ic::CHEVRON_DOWN,
        t(lang, "jobs.collapse"),
        |s: &mut State, tx: &mut Tx| s.toggle_jobs_panel(tx),
    ));

    // Running first, then waiting, then finished (newest first), so what is happening now is
    // always at the top.
    let mut order: Vec<&Job> = s.jobs.iter().collect();
    order.sort_by_key(|j| {
        let rank = match j.status {
            JobStatus::Running | JobStatus::Waiting { .. } | JobStatus::Cancelling => 0,
            JobStatus::Queued => 1,
            _ => 2,
        };
        let id = if rank == 2 { u64::MAX - j.id } else { j.id };
        (rank, id)
    });
    let mut list = col().key("jobs-rows").w_full().pb(6.0);
    for (i, job) in order.into_iter().enumerate() {
        if i > 0 {
            list = list.child(
                el().mx(14.0)
                    .h(p.hair)
                    .fill(p.k.c.border_muted)
                    .a11y_hidden(),
            );
        }
        list = list.child(job_row(job, p, lang, now_ms));
    }
    let scroller = col()
        .key("jobs-scroll")
        .w_full()
        .max_h(300.0)
        .scroll(ScrollSpec::default())
        .child(list)
        .scroll_bar_styled(ScrollBarStyle::scroll_view(p.k));

    floating(
        col()
            .key("jobs-card")
            .role("region")
            .label(t(lang, "jobs.title"))
            .w(CARD_W)
            .child(header)
            .child(
                el().w_full()
                    .h(p.hair)
                    .fill(p.k.c.border_muted)
                    .a11y_hidden(),
            )
            .child(scroller),
        p,
    )
}

fn status_text(job: &Job, lang: Lang, now_ms: i64) -> (String, Color, Option<f32>) {
    let ratio = || {
        if job.total == 0 {
            0.0
        } else {
            (job.done as f32 / job.total as f32).clamp(0.0, 1.0)
        }
    };
    let done = job.done.min(job.total).to_string();
    let total = job.total.to_string();
    match job.status {
        JobStatus::Queued => (t(lang, "jobs.queued").to_string(), Color::TRANSPARENT, None),
        JobStatus::Running => {
            let line = if job.kind == JobKind::Single {
                t(lang, "jobs.downloading").to_string()
            } else if job.current.is_empty() {
                tf(
                    lang,
                    "jobs.progress_plain",
                    &[("done", done.as_str()), ("total", total.as_str())],
                )
            } else {
                tf(
                    lang,
                    "jobs.progress",
                    &[
                        ("done", done.as_str()),
                        ("total", total.as_str()),
                        ("title", job.current.as_str()),
                    ],
                )
            };
            let r = if job.kind == JobKind::Single {
                None
            } else {
                Some(ratio())
            };
            (line, Color::TRANSPARENT, r)
        }
        JobStatus::Waiting { until_ms } => {
            let left = (until_ms - now_ms + 999) / 1000;
            let line = if left > 90 {
                // Scratch doesn't say when its limit lifts; only that it takes ten minutes at most.
                t(lang, "jobs.rate_wait_long").to_string()
            } else if left > 0 {
                tf(lang, "jobs.rate_wait", &[("secs", &left.to_string())])
            } else {
                t(lang, "jobs.rate_wait_soon").to_string()
            };
            (line, Color::TRANSPARENT, Some(ratio()))
        }
        JobStatus::Cancelling => (
            t(lang, "jobs.cancelling").to_string(),
            Color::TRANSPARENT,
            Some(ratio()),
        ),
        JobStatus::Done | JobStatus::Partial | JobStatus::Failed | JobStatus::Cancelled => (
            job.summary.clone().unwrap_or_default(),
            Color::TRANSPARENT,
            None,
        ),
    }
}

fn job_row(job: &Job, p: Paint, lang: Lang, now_ms: i64) -> El {
    let id = job.id;
    let (line, _, ratio) = status_text(job, lang, now_ms);
    let (icon, icon_color) = match job.status {
        JobStatus::Done => (ic::CHECK, p.success()),
        JobStatus::Partial | JobStatus::Failed => (ic::WARNING, p.danger()),
        JobStatus::Cancelled => (ic::CLOSE, p.muted()),
        JobStatus::Waiting { .. } => (ic::HISTORY, p.warning()),
        _ if job.kind.is_upload() => (ic::UPLOAD, p.text()),
        JobStatus::Queued => (ic::DOWNLOAD, p.muted()),
        _ => (ic::DOWNLOAD, p.text()),
    };
    let line_color = match job.status {
        JobStatus::Failed => p.danger(),
        JobStatus::Waiting { .. } => p.warning(),
        _ => p.muted(),
    };
    let title_color = if job.status == JobStatus::Queued || job.status == JobStatus::Cancelled {
        p.muted()
    } else {
        p.text()
    };

    let mut info = col()
        .grow(1.0)
        .shrink()
        .gap(3.0)
        .child(
            text(job.label.clone())
                .font(TextStyle::new(12.5, 500.0).lh(17.0))
                .color(title_color)
                .truncate(),
        )
        .child(text(line).font(DESCRIPTION).color(line_color).truncate());
    if let Some(r) = ratio {
        info = info.child(el().w_full().pt(3.0).child(bar(p, r)));
    }

    let mut e = row()
        .key(format!("job-{id}"))
        .w_full()
        .min_h(52.0)
        .pl(14.0)
        .pr(6.0)
        .py(8.0)
        .gap(10.0)
        .center_y()
        .child(
            row()
                .w(18.0)
                .center()
                .child(rune::icon(icon, 15.0).color(icon_color)),
        )
        .child(info);

    if job.status.is_active() && job.status != JobStatus::Cancelling {
        e = e.child(widgets::icon_button_ghost(
            p,
            &format!("job-cancel-{id}"),
            ic::CLOSE,
            t(lang, "jobs.cancel"),
            move |s: &mut State, tx: &mut Tx| s.cancel_job(id, tx),
        ));
    } else if job.kind.is_upload() && !job.results.is_empty() {
        e = e.child(widgets::quiet_button(
            p,
            &format!("job-results-{id}"),
            t(lang, "jobs.results"),
            move |s: &mut State, tx: &mut Tx| s.open_job_results(id, tx),
        ));
    }
    e
}

fn bar(p: Paint, ratio: f32) -> El {
    let r = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut b = row().w_full().h(3.0).radius(1.5).fill(p.k.c.layer_03);
    if r > 0.0 {
        b = b.child(el().h_full().radius(1.5).fill(p.k.c.text_base).grow(r));
    }
    if r < 1.0 {
        b = b.child(el().h_full().grow((1.0 - r).max(0.001)));
    }
    b
}
