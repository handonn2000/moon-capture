//! Every text of the app, in both languages.
//!
//! Vietnamese names of things in macOS are those that Apple uses.

use crate::{
    format::{clock, count, length, size},
    locale::Locale,
    update::Version,
};

/// The texts in one language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Text(pub Locale);

macro_rules! texts {
    ($($name:ident: $en:literal, $vi:literal;)*) => {
        impl Text {
            $(
                #[doc = concat!("“", $en, "”")]
                #[must_use]
                pub fn $name(self) -> &'static str {
                    self.0.pick($en, $vi)
                }
            )*
        }
    };
}

texts! {
    // Commands
    choose: "Choose a Window or App…", "Chọn cửa sổ hoặc app…";
    record_screen: "Record This Screen", "Ghi cả màn hình này";
    pause: "Pause", "Tạm dừng";
    resume: "Resume", "Ghi tiếp";
    stop: "Stop and Save", "Dừng và lưu";
    mute: "Turn Off My Microphone", "Tắt micro của tôi";
    unmute: "Turn On My Microphone", "Bật micro của tôi";
    change_microphone: "Change Microphone", "Đổi micro";
    open_folder: "Open Recordings Folder", "Mở thư mục bản ghi";
    change_folder: "Change Folder…", "Đổi thư mục…";
    settings_menu: "Settings…", "Cài đặt…";
    quit: "Quit MoonCapture", "Thoát MoonCapture";
    open_transcript: "Open Transcript", "Mở transcript";
    show_in_finder: "Show in Finder", "Hiện trong Finder";
    open_system_settings: "Open System Settings", "Mở Cài đặt hệ thống";
    download: "Download", "Tải về";
    download_again: "Download Again", "Tải lại";
    cancel: "Cancel", "Huỷ";
    remove: "Remove", "Xoá";
    try_again: "Try Again", "Thử lại";
    skip: "Skip", "Bỏ qua";
    close: "Close", "Đóng";
    allow: "Allow", "Cho phép";
    add_word: "Add a Word", "Thêm từ";
    website: "View on GitHub", "Xem trên GitHub";
    update: "Update", "Cập nhật";
    open_again: "Open Again Now", "Mở lại ngay";

    // State
    starting: "Starting…", "Đang bắt đầu…";
    saving: "Saving…", "Đang lưu…";
    paused: "Paused", "Đang tạm dừng";
    not_recorded: "This part is not recorded", "Đoạn này không được ghi";
    muted: "Your microphone is off", "Micro của bạn đang tắt";
    others: "Others", "Người khác";
    me: "Me", "Tôi";
    ready: "ready", "sẵn sàng";
    needs_you: "needs your attention", "cần bạn xem";
    whole_screen: "Screen", "Màn hình";
    recent: "Recent", "Gần đây";
    waiting_for_model: "The transcript waits for the speech model",
        "Transcript đang chờ bộ nhận giọng nói";
    waiting_for_turn: "The transcript follows after the previous one",
        "Transcript sẽ được viết sau bản trước";
    transcript_starts: "The transcript starts with the first words",
        "Transcript bắt đầu khi có người nói";

    // Warnings while recording
    no_microphone: "No microphone is connected.", "Không có micro nào đang kết nối.";
    microphone_denied: "The microphone is not allowed, so your voice is not recorded.",
        "Chưa có quyền dùng micro nên không ghi được tiếng của bạn.";
    slow_start: "macOS has not answered yet. If it asks for a permission, please allow it.",
        "macOS chưa trả lời. Nếu có câu hỏi xin quyền, bạn hãy cho phép.";
    interrupted: "macOS has interrupted the recording. MoonCapture is starting it again.",
        "macOS vừa ngắt việc ghi. App đang tự nối lại.";
    no_system_sound: "The sound of the Mac cannot be recorded right now. MoonCapture keeps trying.",
        "Chưa thu được tiếng của máy. App đang thử lại.";
    window_closed: "The window is closed or hidden, so the picture stands still. The sound is still \
        recorded.",
        "Cửa sổ đã đóng hoặc đang bị ẩn nên hình đứng yên. Tiếng vẫn được ghi.";

    icon_hidden: "macOS hides the icon, usually because the menu bar is full. Open MoonCapture \
        again to see this panel.",
        "macOS đang ẩn biểu tượng của app, thường là vì thanh menu hết chỗ. Mở lại app để thấy \
        bảng này.";

    // Permissions
    screen_missing: "Screen recording is not allowed yet", "Chưa có quyền ghi màn hình";
    screen_missing_note: "Turn on MoonCapture in System Settings › Privacy & Security › Screen & \
        System Audio Recording, then open the app again.",
        "Trong Cài đặt hệ thống › Quyền riêng tư & Bảo mật › Bản ghi âm thanh hệ thống & màn \
        hình, bật MoonCapture rồi mở lại app.";

    // Speech model
    model_missing: "The speech model is missing", "Chưa có bộ nhận giọng nói";
    model_broken: "The speech model could not be downloaded", "Chưa tải được bộ nhận giọng nói";
    model_loading: "Downloading the speech model", "Đang tải bộ nhận giọng nói";
    no_network: "Waiting for the network", "Đang chờ mạng";

    // Transcript
    writing: "Writing the transcript", "Đang viết transcript";
    transcript_done: "The transcript is ready", "Transcript đã xong";
    transcript_failed: "The transcript was not written", "Chưa viết được transcript";
    transcript_failed_note: "The video is not affected. You can try again.",
        "Video không bị ảnh hưởng. Bạn có thể thử lại.";

    // New version of the app
    new_version_note: "The app downloads it and opens again. Recordings and settings stay.",
        "App sẽ tải về rồi tự mở lại. Bản ghi và cài đặt vẫn giữ nguyên.";
    updating: "Downloading the new version", "Đang tải bản mới";
    updating_note: "The app opens again by itself.", "Tải xong app sẽ tự mở lại.";
    update_ready: "The new version is ready", "Bản mới đã sẵn sàng";
    update_ready_note: "The app only has to be opened again.", "Chỉ cần mở lại app là dùng được.";
    update_failed: "The app was not updated", "Chưa cập nhật được";
    update_failed_note: "This version still works. Try again, or use the command on GitHub.",
        "Bản đang dùng vẫn chạy bình thường. Bạn thử lại, hoặc cài bằng lệnh trên GitHub.";

    // Sources
    system_sound: "Sound of the Mac", "Tiếng của máy";
    every_app: "All Apps", "Mọi ứng dụng";
    chosen_app: "Only the Recorded App", "Chỉ app đang ghi";
    off: "Off", "Tắt";
    microphone: "Microphone", "Micro";
    default_microphone: "System Default", "Mặc định của máy";
    transcript: "Transcript", "Transcript";
    vietnamese: "Vietnamese with English Words", "Tiếng Việt xen tiếng Anh";
    english: "English", "Tiếng Anh";

    // Problems
    not_started: "The recording did not start", "Chưa ghi được";
    has_stopped: "The recording has stopped", "Bản ghi đã dừng";
    no_display: "There is no screen to record.", "Không có màn hình nào để ghi.";
    nothing_captured: "There was neither a picture nor sound.", "Không có hình và cũng không có tiếng.";
    too_slow: "The Mac was too busy to keep up.", "Máy quá tải nên không ghi kịp.";
    no_answer: "macOS did not answer. Try again, or restart the Mac if it stays like this.",
        "macOS không trả lời. Bạn thử lại nhé, nếu vẫn vậy thì khởi động lại máy.";
    disk_full: "The disk has less than 500 MB left.", "Ổ đĩa còn dưới 500 MB.";
    disk_low: "The disk is almost full", "Ổ đĩa sắp đầy";
    stopped_disk: "Stopped because the disk is full", "Đã dừng vì ổ đĩa đầy";

    // Settings
    settings: "Settings", "Cài đặt";
    page_video: "Recording", "Ghi hình";
    page_sound: "Sound", "Tiếng";
    page_transcript: "Transcript", "Transcript";
    page_words: "Words", "Từ hay sai";
    page_general: "General", "Chung";
    save_to: "Save to", "Lưu vào";
    show_pointer: "Show the mouse pointer", "Hiện con trỏ chuột";
    picture: "Picture", "Hình";
    video_size: "Size", "Kích thước";
    video_size_note: "The longest side of the picture.", "Cạnh dài nhất của khung hình.";
    native: "Original", "Gốc";
    frame_rate: "Pictures per second", "Số hình mỗi giây";
    frame_rate_note: "30 is enough for meetings and slides.", "30 là đủ cho cuộc họp và slide.";
    codec: "Format", "Định dạng";
    codec_note: "HEVC is smaller. H.264 plays everywhere.",
        "HEVC nhỏ hơn. H.264 mở được ở mọi nơi.";
    quality: "Quality", "Chất lượng";
    standard: "Standard", "Thường";
    high: "High", "Cao";
    system_sound_note: "Only the recorded app keeps music and alerts out.",
        "Chỉ app đang ghi thì không lẫn nhạc và thông báo.";
    microphone_note: "The default follows the headset that you plug in during a meeting.",
        "Theo micro mặc định của macOS, kể cả khi bạn cắm tai nghe giữa cuộc họp.";
    level: "Level", "Mức tiếng";
    level_note: "Say a few words. This bar should move.", "Nói thử vài từ, vạch này phải chạy.";
    headphones: "Headphones give the best result. With loudspeakers, the microphone also hears \
        the other side, and MoonCapture leaves the repeated words out of the transcript.",
        "Đeo tai nghe cho kết quả tốt nhất. Khi dùng loa ngoài, micro cũng nghe thấy phía bên \
        kia, và app sẽ lọc bớt phần bị lặp khi viết transcript.";
    write_transcript: "Write a transcript", "Viết transcript";
    write_transcript_note: "Saved as .srt and .md next to the video.",
        "Lưu thành file .srt và .md cạnh video.";
    language: "Main language", "Ngôn ngữ chính";
    language_note: "English words in Vietnamese sentences are recognised as well.",
        "Từ tiếng Anh xen giữa câu tiếng Việt vẫn được nhận.";
    vietnamese_short: "Vietnamese", "Tiếng Việt";
    punctuation: "Add punctuation", "Thêm dấu câu";
    punctuation_note: "Fills in what is missing and never changes a word. Vietnamese only.",
        "Bổ sung chỗ máy bỏ sót, không sửa lời nói. Chỉ cho tiếng Việt.";
    model: "Speech model", "Bộ nhận giọng nói";
    compact: "Compact", "Gọn";
    compact_note: "Fast and light, for every Mac with Apple silicon.",
        "Nhanh, nhẹ, hợp với mọi máy Apple Silicon.";
    accurate: "Accurate", "Chính xác";
    accurate_note: "Hears English words better. For Macs with 16 GB of memory or more.",
        "Nghe từ tiếng Anh tốt hơn. Nên có 16 GB bộ nhớ.";
    tiny: "Tiny", "Siêu nhẹ";
    tiny_note: "For Macs with little memory or disk space. Gets more English words wrong.",
        "Cho máy ít bộ nhớ hoặc ít chỗ trống. Hay nghe nhầm từ tiếng Anh hơn.";
    model_note: "Runs on this Mac while you record. Speech is never sent anywhere.",
        "Chạy trên máy này trong lúc ghi. Tiếng nói không gửi đi đâu.";
    words_note: "Names and terms that are often heard wrong.",
        "Tên riêng và thuật ngữ mà máy thường nghe nhầm.";
    heard_as: "Heard as", "Máy nghe thành";
    written_as: "Write as", "Viết lại là";
    login_item: "Open at login", "Mở cùng máy";
    appearance: "Appearance", "Giao diện";
    automatic: "Automatic", "Theo máy";
    light: "Light", "Sáng";
    dark: "Dark", "Tối";
    app_language: "Language of the app", "Ngôn ngữ của app";
    look_for_updates: "Look for new versions", "Tự tìm bản mới";
    look_for_updates_note: "Asks GitHub a few times a day. Installs nothing without your click.",
        "Hỏi GitHub vài lần mỗi ngày. Chỉ cài khi bạn bấm cập nhật.";
    open_source: "Open source, MIT licence.", "Mã nguồn mở, giấy phép MIT.";

    // First start
    welcome: "Welcome to MoonCapture", "Chào mừng đến với MoonCapture";
    welcome_note: "Records meetings and writes down what was said, on this Mac.",
        "Ghi cuộc họp và viết lại lời nói, ngay trên máy của bạn.";
    welcome_screen: "Screen and sound of the Mac", "Màn hình và tiếng của máy";
    welcome_screen_note: "To record the meeting window and to hear the others. macOS opens the \
        settings where you turn it on.",
        "Để quay cửa sổ họp và nghe được người khác nói. macOS sẽ mở phần cài đặt để bạn bật.";
    welcome_microphone_note: "To record your voice on a track of its own, so that the transcript \
        knows who is speaking.",
        "Để ghi tiếng của bạn trên một đường riêng, nhờ vậy transcript biết ai đang nói.";
    allowed: "Allowed", "Đã bật";
    denied: "Not Allowed", "Chưa có quyền";
    begin: "Get Started", "Bắt đầu dùng";
    consent: "Tell everybody before you record a meeting.",
        "Hãy cho mọi người biết trước khi bạn ghi cuộc họp.";
}

impl Text {
    /// There is a new version of the app.
    #[must_use]
    pub fn new_version(self, version: Version) -> String {
        match self.0 {
            Locale::En => format!("MoonCapture {version} is available"),
            Locale::Vi => format!("Đã có MoonCapture {version}"),
        }
    }

    /// The same as a command.
    #[must_use]
    pub fn update_to(self, version: Version) -> String {
        format!("{} {version}", self.0.pick("Update to", "Cập nhật lên"))
    }

    /// Title of the panel while recording.
    #[must_use]
    pub fn recording(self, title: &str) -> String {
        format!("{} {title}", self.0.pick("Recording", "Đang ghi"))
    }

    /// The switch that only changes what the user hears.
    #[must_use]
    pub fn mute_app(self, title: &str, mute: bool) -> String {
        match (self.0, mute) {
            (Locale::En, true) => format!("Mute {title} for Me"),
            (Locale::En, false) => format!("Unmute {title} for Me"),
            (Locale::Vi, true) => format!("Tắt tiếng {title} ở loa"),
            (Locale::Vi, false) => format!("Bật lại tiếng {title} ở loa"),
        }
    }

    /// The recording is not affected, which is the first question that users have.
    #[must_use]
    pub fn app_muted(self, title: &str) -> String {
        match self.0 {
            Locale::En => format!("{title} is muted for you, not in the recording"),
            Locale::Vi => format!("Loa đang tắt tiếng {title}, video vẫn có tiếng"),
        }
    }

    /// Both switches are off.
    #[must_use]
    pub fn both_muted(self, title: &str) -> String {
        match self.0 {
            Locale::En => format!("Your microphone is off, {title} is muted for you"),
            Locale::Vi => format!("Micro đang tắt, loa đang tắt tiếng {title}"),
        }
    }

    /// macOS has refused to mute the app.
    #[must_use]
    pub fn cannot_mute(self, title: &str) -> String {
        match self.0 {
            Locale::En => format!(
                "macOS does not let MoonCapture mute {title}. In System Settings › Privacy & \
                Security › Screen & System Audio Recording, turn on MoonCapture under \
                \u{201c}System Audio Recording Only\u{201d}."
            ),
            Locale::Vi => format!(
                "macOS chưa cho app tắt tiếng {title}. Trong Cài đặt hệ thống › Quyền riêng tư & \
                Bảo mật › Bản ghi âm thanh hệ thống & màn hình, bật MoonCapture ở phần chỉ ghi \
                âm thanh hệ thống."
            ),
        }
    }

    /// Below the clock. `time` is a time of the day.
    #[must_use]
    pub fn started_at(self, time: &str) -> String {
        format!("{} {time}", self.0.pick("Started at", "Bắt đầu lúc"))
    }

    /// Nothing comes from a microphone.
    #[must_use]
    pub fn quiet(self, microphone: &str) -> String {
        let rest =
            self.0.pick("has sent no sound for 30 seconds.", "không gửi tiếng trong 30 giây qua.");
        format!("{microphone} {rest}")
    }

    /// How much longer the disk lasts.
    #[must_use]
    pub fn disk_left(self, free: u64, left_ms: u64) -> String {
        let (free, left) = (size(free, self.0), length(left_ms, self.0));
        match self.0 {
            Locale::En => format!(
                "The disk has {free} left, enough for about {left}. At 500 MB the recording \
                 stops and is saved."
            ),
            Locale::Vi => format!(
                "Ổ đĩa còn {free}, đủ ghi khoảng {left} nữa. Còn 500 MB thì app tự dừng và lưu."
            ),
        }
    }

    /// The same as a notification.
    #[must_use]
    pub fn disk_notice(self, left_ms: u64) -> String {
        let left = length(left_ms, self.0);
        match self.0 {
            Locale::En => {
                format!("Enough for about {left}. Then the recording stops and is saved.")
            }
            Locale::Vi => format!("Còn ghi được khoảng {left}. Tới lúc đó app tự dừng và lưu."),
        }
    }

    /// How far the transcript is while the recording runs.
    #[must_use]
    pub fn reached(self, ms: u64) -> String {
        format!(
            "{} {}",
            self.0.pick("Transcript written up to", "Transcript đã viết tới"),
            clock(ms)
        )
    }

    /// The movie can be watched while the transcript is written.
    #[must_use]
    pub fn movie_ready(self, title: &str) -> String {
        match self.0 {
            Locale::En => format!("The {title} video is saved and ready to watch"),
            Locale::Vi => format!("Video {title} đã lưu, xem được ngay"),
        }
    }

    /// Length and words of a finished transcript.
    #[must_use]
    pub fn done_note(self, title: &str, length_ms: u64, words: usize) -> String {
        let length = length(length_ms, self.0);
        if words == 0 {
            return format!(
                "{title}, {length}. {}",
                self.0.pick("Nobody spoke.", "Không có ai nói.")
            );
        }
        format!("{title}, {length}, {} {}", count(words, self.0), self.0.pick("words", "từ"))
    }

    /// A finished transcript as a notification.
    #[must_use]
    pub fn done_notice(self, title: &str, length_ms: u64) -> String {
        let rest = self.0.pick("Saved next to the video.", "Đã lưu cạnh video.");
        format!("{title}, {}. {rest}", length(length_ms, self.0))
    }

    /// Why a recording ended by itself.
    #[must_use]
    pub fn stopped_window(self, title: &str) -> String {
        match self.0 {
            Locale::En => format!("Stopped because the {title} window is closed"),
            Locale::Vi => format!("Đã dừng vì cửa sổ {title} đóng"),
        }
    }

    /// What is left of a recording that ended by itself.
    #[must_use]
    pub fn saved_notice(self, length_ms: u64, with_transcript: bool) -> String {
        let length = length(length_ms, self.0);
        let saved = match self.0 {
            Locale::En => format!("The recording of {length} is saved."),
            Locale::Vi => format!("Bản ghi {length} đã lưu."),
        };
        let rest = self.0.pick("The transcript follows.", "Transcript đang được viết tiếp.");
        if with_transcript { format!("{saved} {rest}") } else { saved }
    }

    /// The recorded window was closed.
    #[must_use]
    pub fn window_closed_notice(self, title: &str) -> (String, &'static str) {
        let title = match self.0 {
            Locale::En => format!("The {title} window is closed"),
            Locale::Vi => format!("Cửa sổ {title} đã đóng"),
        };
        let text = self.0.pick(
            "The sound is still recorded. After five silent minutes the recording stops and is saved.",
            "Tiếng vẫn được ghi. Nếu 5 phút không nghe thấy gì nữa, app tự dừng và lưu.",
        );
        (title, text)
    }

    /// A recording that a crash interrupted. `day` is a day such as `yesterday`.
    #[must_use]
    pub fn recovered(self, day: &str) -> String {
        match self.0 {
            Locale::En => format!("Saved the recording from {day}"),
            Locale::Vi => format!("Đã cứu được bản ghi {day}"),
        }
    }

    /// What is left of it.
    #[must_use]
    pub fn recovered_note(self, length_ms: u64) -> String {
        let length = length(length_ms, self.0);
        match self.0 {
            Locale::En => format!(
                "MoonCapture was interrupted while recording. The video of {length} can be \
                 played, and the transcript follows."
            ),
            Locale::Vi => format!(
                "App bị ngắt giữa lúc ghi. Video {length} vẫn mở được, transcript đang được viết \
                 tiếp."
            ),
        }
    }

    /// What a download gives.
    #[must_use]
    pub fn download_note(self, bytes: u64) -> String {
        let size = size(bytes, self.0);
        match self.0 {
            Locale::En => format!("Download {size} once to get transcripts."),
            Locale::Vi => format!("Tải một lần {size} để có transcript."),
        }
    }

    /// What the speech model is for, at the first start. Its size is zero until it is known.
    #[must_use]
    pub fn welcome_model_note(self, bytes: u64) -> String {
        let download = match (self.0, bytes) {
            (Locale::En, 0) => "A single download.".into(),
            (Locale::Vi, 0) => "Tải một lần.".into(),
            (Locale::En, _) => format!("A single download of {}.", size(bytes, self.0)),
            (Locale::Vi, _) => format!("Tải một lần {}.", size(bytes, self.0)),
        };
        let rest = self.0.pick(
            "After that, transcripts are written on this Mac and speech is never sent anywhere.",
            "Sau đó transcript chạy trên máy này, tiếng nói không gửi đi đâu.",
        );
        format!("{download} {rest}")
    }

    /// How far a download is.
    #[must_use]
    pub fn downloaded(self, done: u64, total: u64) -> String {
        format!("{} / {}", size(done, self.0), size(total, self.0))
    }

    /// A model that can be used.
    #[must_use]
    pub fn model_ready(self, bytes: u64) -> String {
        format!("{}, {}", self.0.pick("Downloaded", "Đã tải"), size(bytes, self.0))
    }

    /// How much a recording takes with these settings.
    #[must_use]
    pub fn estimate(self, bytes_per_hour: u64) -> String {
        let size = size(bytes_per_hour, self.0);
        match self.0 {
            Locale::En => format!("At most {size} per hour."),
            Locale::Vi => format!("Tối đa {size} mỗi giờ."),
        }
    }

    /// A folder or file that cannot be written.
    #[must_use]
    pub fn file_error(self, error: &str) -> String {
        let words = self.0.pick("The recording cannot be written:", "Không ghi được file:");
        // The words of macOS come with and without a full stop.
        format!("{words} {}.", error.trim_end_matches('.'))
    }

    /// The version of the app.
    #[must_use]
    pub fn version(self, version: &str) -> String {
        format!("{} {version}", self.0.pick("Version", "Phiên bản"))
    }

    /// The default microphone, with its name if it is known.
    #[must_use]
    pub fn default_with_name(self, name: Option<&str>) -> String {
        match name {
            Some(name) => format!("{} ({name})", self.default_microphone()),
            None => self.default_microphone().to_owned(),
        }
    }
}
