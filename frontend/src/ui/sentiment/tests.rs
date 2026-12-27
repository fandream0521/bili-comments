use super::*;
#[cfg(test)]
#[test]
fn v2_sentiment_window() -> Result<()> {
    use crate::ui::{Library, Screen};
    use backend::store::Page;
    let tmp = std::env::temp_dir().join(format!("sentiment-window-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let mut db = Store::open(":memory:")?;
    let mut page: Page = serde_json::from_value(
        serde_json::json!({"bv":"BV1pjmDznE1N","title":"改版讨论","gate":false,"rows":[{"id":"1","uid":"1","name":"用户","body":"这个改版真是太好用了","root":"","parent":"","time":"2026-12-01 12:23","likes":0}]}),
    )?;
    for n in 2..=100 {
        let mut row = page.rows[0].clone();
        row.id = n.to_string();
        row.time = format!("2026-12-{:02} 12:00", 1 + n % 5);
        page.rows.push(row);
    }
    db.merge(&page, &mut Default::default())?;
    let job = db.new_sentiment(&Scope::new("本次改版", false, "", "", "", 0))?;
    for start in [0, 20, 40, 60] {
        let batch = db.next_batch(job, PENDING, 0)?;
        let answers = (start..start + 20)
            .map(|i| {
                Answer::good(
                    LABELS[match i % 20 {
                        0..=7 => 0,
                        8..=11 => 1,
                        12..=16 => 2,
                        17..=18 => 3,
                        _ => 4,
                    }],
                    "明确支持改版",
                )
            })
            .collect::<Vec<_>>();
        db.finish_sentiment(job, &batch, &answers)?;
    }
    let icon = cpui::Bitmap::from_png(include_bytes!("../../../assets/icon.png"))?;
    let mut app = Library::new(db, backend::services::storage::Storage::under(&tmp), icon)?;
    app.nav.screen = Screen::Stats;
    app.stats.select_video(String::new(), 0, 4);
    for (dark, w, h) in [(false, 1240, 780), (true, 900, 575)] {
        let mut target = cpui::Offscreen::new(w as f32, h as f32, 1.)?;
        let mut ctx = cpui::Context::new(crate::ui::theme(dark));
        app.trends = Default::default();
        for screen in 0..3 {
            match screen {
                1 => app.trends.open(job, Filter::category(0)),
                2 => app.trends.select(0),
                _ => {}
            }
            for _ in 0..3 {
                ctx.frame(&mut target, &mut app);
            }
            assert!(app.trends.notice.is_empty(), "{}", app.trends.notice);
            if screen == 0 {
                assert_eq!(app.trends.metrics.counts.0, [32, 16, 20, 8, 4, 20, 0, 0]);
            }
            if let Some(out) = std::env::var_os("SENTIMENT_RENDER") {
                let pixels: Vec<u8> = target
                    .snapshot()
                    .pixels
                    .iter()
                    .flat_map(|p| {
                        let [_, r, g, b] = p.to_be_bytes();
                        [r, g, b]
                    })
                    .collect();
                image::save_buffer(
                    std::path::PathBuf::from(out).join(format!("sent-{screen}-{w}.png")),
                    &pixels,
                    w,
                    h,
                    image::ColorType::Rgb8,
                )?;
            }
        }
    }
    Ok(())
}

#[test]
fn v2_sentiment_mock_pause_retry() -> Result<()> {
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let worker = std::thread::spawn(move || -> Result<()> {
        for (step, size) in [20, 1, 1].into_iter().enumerate() {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(4)))?;
            let mut buf = BufReader::new(&stream);
            let mut n = 0;
            loop {
                let mut line = String::new();
                ensure!(buf.read_line(&mut line)? > 0, "缺少请求头");
                if line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    n = v.trim().parse()?;
                }
            }
            let mut data = vec![0; n];
            buf.read_exact(&mut data)?;
            let msg = serde_json::from_slice::<Value>(&data)?;
            let input = msg["messages"][1]["content"].as_str().unwrap();
            assert!(
                !input.contains("示例昵称")
                    && !input.contains("BV1")
                    && !input.contains("123456789")
            );
            let parsed: Value = serde_json::from_str(input)?;
            assert_eq!(parsed["评论"].as_array().unwrap().len(), size);
            assert_eq!(parsed["评价对象"], "改版");
            let answers = (1..=size)
                .filter(|id| step != 0 || *id != 8)
                .map(|id| json!({"id":id,"label":"neutral","reason":"提问"}))
                .collect::<Vec<_>>();
            let body =
                json!({"choices":[{"message":{"content":json!(answers).to_string()}}]}).to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )?;
        }
        Ok(())
    });
    let mut db = Store::open(":memory:")?;
    let rows=(0..21).map(|i|json!({"id":i.to_string(),"name":"示例昵称","uid":"123456789","parent":"","root":"","time":"2026-12-01","body":"回复 @示例昵称：何时改版？","likes":0})).collect::<Vec<_>>();
    db.merge(
        &serde_json::from_value(
            json!({"bv":"BV1pjmDznE1N","title":"讨论","gate":false,"rows":rows}),
        )?,
        &mut Default::default(),
    )?;
    let id = db.new_sentiment(&Scope::new("改版", false, "", "", "", 0))?;
    let mut panel = Panel::default();
    let a = Analysis {
        url: format!("http://{addr}/v1/chat/completions"),
        model: "test".into(),
        ..Default::default()
    };
    panel.select(id);
    for (i, state) in [PENDING, PENDING, FAILED].into_iter().enumerate() {
        panel.start(
            &db,
            &a,
            Request {
                job: db.sentiment_jobs()?.remove(0),
                url: a.url.clone(),
                model: a.model.clone(),
                state,
            },
        )?;
        panel.poll(&mut db, &a);
        if i == 0 {
            panel.run.as_mut().unwrap().pause();
        }
        let start = std::time::Instant::now();
        while panel.busy() && start.elapsed() < Duration::from_secs(6) {
            std::thread::sleep(Duration::from_millis(10));
            panel.poll(&mut db, &a);
        }
        assert!(!panel.busy());
        assert_eq!(
            db.sentiment_metrics(id)?.counts.done(),
            [19, 20, 21][i],
            "{}",
            panel.notice
        );
    }
    worker.join().unwrap()?;
    Ok(())
}
