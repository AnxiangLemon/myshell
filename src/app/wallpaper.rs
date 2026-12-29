//! Load off the UI thread. A new selection or removal drops the previous
//! receiver, so a late decoder cannot replace the user's latest choice.
use super::*;
use crate::workspace::{MAX_OPACITY, MIN_OPACITY};

impl App {
    pub(super) fn load_wallpaper(&mut self, path: PathBuf) {
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("wallpaper".into())
            .spawn(move || {
                let result = Wallpaper::load(&path).and_then(|image| {
                    let name = path
                        .into_os_string()
                        .into_string()
                        .map_err(|_| anyhow::anyhow!("无法保存图片路径"))?;
                    Ok((name, image))
                });
                let _ = tx.send(result);
            });
        if worker.is_err() {
            self.toast("无法启动背景图片加载任务");
            return;
        }
        self.loading_wallpaper = Some(rx);
        self.timer(WALLPAPER, 40);
        self.invalidate();
    }

    pub(super) fn poll_wallpaper(&mut self) {
        let Some(rx) = &self.loading_wallpaper else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                self.timer(WALLPAPER, 40);
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("图片加载中断")),
        };
        self.loading_wallpaper = None;
        match result {
            Ok((path, image)) => {
                if self.canvas.set_wallpaper(Some(&image)).is_err() {
                    self.toast("无法显示图片，已保留原背景");
                    return;
                }
                self.wallpaper = Some(image);
                if self.ws.settings.background_image != path {
                    self.ws.settings.background_image = path;
                    self.schedule_save();
                }
            }
            Err(err) => self.toast(format!("背景未更改 · {err}")),
        }
    }

    pub(super) fn clear_wallpaper(&mut self) {
        self.loading_wallpaper = None;
        self.wallpaper = None;
        let _ = self.canvas.set_wallpaper(None);
        self.ws.settings.background_image.clear();
        self.schedule_save();
    }

    pub(super) fn change_wallpaper_opacity(&mut self, delta: i8) {
        let opacity = &mut self.ws.settings.background_opacity;
        *opacity = opacity
            .saturating_add_signed(delta)
            .clamp(MIN_OPACITY, MAX_OPACITY);
        self.clear_pane_images();
        self.schedule_save();
    }

    pub(super) fn clear_pane_images(&mut self) {
        if let Some(cache) = &mut self.canvas.panes {
            cache.get_mut().clear();
        }
    }

    pub(super) fn restore_canvas(&mut self, mut canvas: Canvas) {
        if canvas.set_wallpaper(self.wallpaper.as_ref()).is_err() {
            self.toast("背景图片暂时无法显示，已使用主题底色");
        }
        self.canvas = canvas;
    }
}
