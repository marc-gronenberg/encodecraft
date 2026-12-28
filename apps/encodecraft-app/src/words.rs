craft::ui::words! {
    /// The window's words.
    pub struct AppWords {
        queue: "encodecraft.queue" = "Queue";
        settings: "encodecraft.settings" = "Settings";
        empty: "encodecraft.empty" = "Add files, or drop them on this window.";
        drop: "encodecraft.drop" = "Add to the queue";
        nothing_selected: "encodecraft.nothingSelected" = "Select a file in the queue to change its settings.";
        several: count "encodecraft.several" = "{n} file selected" | "{n} files selected";
        waiting: count "encodecraft.waiting" = "{n} file waiting" | "{n} files waiting";
        converting: template "encodecraft.converting" = "Converting {name}";
        finished: "encodecraft.finished" = "The queue is finished.";
        failures: count "encodecraft.failures" = "{n} file failed" | "{n} files failed";
        new_files: "encodecraft.newFiles" = "New files";
        custom: "encodecraft.custom" = "Custom";
        preset: "encodecraft.preset" = "Preset";
        own_presets: "encodecraft.ownPresets" = "My presets";
        source: "encodecraft.source" = "Source";
        reading: "encodecraft.reading" = "Reading the file…";
        picture: "encodecraft.picture" = "Picture";
        sound: "encodecraft.sound" = "Sound";
        output: "encodecraft.output" = "Output";
        format: "encodecraft.format" = "Format";
        file_type: "encodecraft.fileType" = "File type";
        hardware: "encodecraft.hardware" = "Use the Mac’s hardware encoder";
        more_video: "encodecraft.moreVideo" = "More video formats";
        more_sound: "encodecraft.moreSound" = "More sound formats";
        size: "encodecraft.size" = "Largest size";
        like_source: "encodecraft.likeSource" = "Like the source";
        frame_rate: "encodecraft.frameRate" = "Frame rate";
        fps: template "encodecraft.fps" = "{n} fps";
        rate: "encodecraft.rate" = "Controlled by";
        by_quality: "encodecraft.byQuality" = "Quality";
        by_bit_rate: "encodecraft.byBitRate" = "Bit rate";
        quality: "encodecraft.quality" = "Quality";
        quality_help: "encodecraft.qualityHelp" = "0 is the best, 51 the smallest file.";
        bit_rate: "encodecraft.bitRate" = "Bit rate";
        speed: "encodecraft.speed" = "Speed";
        fast: "encodecraft.fast" = "Fast";
        balanced: "encodecraft.balanced" = "Balanced";
        best: "encodecraft.best" = "Best compression";
        profile: "encodecraft.profile" = "Profile";
        channels: "encodecraft.channels" = "Channels";
        stereo: "encodecraft.stereo" = "Stereo";
        mono: "encodecraft.mono" = "Mono";
        channel_count: template "encodecraft.channelCount" = "{n} channels";
        choose_sound: "encodecraft.chooseSound" = "The source has no picture. Choose a sound format such as MP3.";
        no_sound: "encodecraft.noSound" = "No sound";
        file: "encodecraft.file" = "File";
        folder: "encodecraft.folder" = "Folder";
        beside: "encodecraft.beside" = "Beside the source";
        running: "encodecraft.running" = "The settings cannot change while the file is converted.";
        interlaced: "encodecraft.interlaced" = "The source is interlaced. Its lines were kept as they are.";
        transparency: "encodecraft.transparency" = "The source has transparency, which this format cannot hold.";
        output_taken: "encodecraft.outputTaken" = "Another file in the queue already uses this path.";
        preset_name: "encodecraft.presetName" = "Name";
        preset_taken: "encodecraft.presetTaken" = "This name belongs to a built-in preset. Choose another one.";
        save_preset: "encodecraft.savePreset" = "Save Preset";
        delete_preset: template "encodecraft.deletePreset" = "Delete the preset “{name}”?";
        delete: "encodecraft.delete" = "Delete";
        quit_running: "encodecraft.quitRunning" = "A file is still being converted or downloaded.";
        quit_lost: "encodecraft.quitLost" = "If you quit now, the unfinished file is discarded.";
        quit: "encodecraft.quit" = "Quit";
        keep_converting: "encodecraft.keepConverting" = "Continue";
        settings_kept: template "encodecraft.settingsNotSaved" = "The settings could not be saved: {error}";
        settings_reset: "encodecraft.settingsReset" = "Some settings could not be read and are back at their defaults.";
        download: "encodecraft.download" = "Download";
        link: "encodecraft.link" = "Link";
        download_what: "encodecraft.downloadWhat" = "Content";
        with_picture: "encodecraft.withPicture" = "Video with sound";
        sound_only: "encodecraft.soundOnly" = "Sound only";
        afterwards: "encodecraft.afterwards" = "Then";
        keep: "encodecraft.keep" = "Keep it as it is";
        convert_with: template "encodecraft.convertWith" = "Convert it with “{preset}”";
        downloads_go: template "encodecraft.downloadsGo" = "Downloads go to “{folder}”. Download only what you are allowed to.";
        tools_missing: "encodecraft.toolsMissing" = "Downloading needs two free programs: yt-dlp and Deno.";
        tools_offer: "encodecraft.toolsOffer" = "They are not part of EncodeCraft. EncodeCraft can get their official versions from GitHub, about 80 MB, and keep them in a folder of its own.";
        tools_get: "encodecraft.toolsGet" = "Get Them";
        tools_coming: "encodecraft.toolsComing" = "Getting yt-dlp and Deno…";
        tools_failed: template "encodecraft.toolsFailed" = "yt-dlp and Deno could not be downloaded: {error}";
        no_link: "encodecraft.noLink" = "This is not a link. It has to start with https://.";
        page: "encodecraft.page" = "Reading the page…";
        loading: "encodecraft.loading" = "Downloading";
        downloading: template "encodecraft.downloading" = "Downloading {name}";
        watched: "encodecraft.watched" = "Watched Folders";
        watching: count "encodecraft.watching" = "{n} folder watched" | "{n} folders watched";
        watch_added: template "encodecraft.watchAdded" = "New files in “{name}” are now converted by themselves. The results go to the folder “EncodeCraft” in it.";
        watch_not: "encodecraft.watchNot" = "Do not watch any more";
        media: "encodecraft.media" = "Video and sound";
        language: "encodecraft.language" = "Language";
        view: "encodecraft.view" = "View";
    }
}

craft::ui::words! {
    /// Why a file could not be converted.
    pub struct ErrorWords {
        open: template "encodecraftError.open" = "“{name}” cannot be opened: {reason}";
        exists: template "encodecraftError.exists" = "“{name}” already exists.";
        is_input: "encodecraftError.isInput" = "The output would overwrite its own source.";
        container: "encodecraftError.container" = "This file type is not recognised.";
        no_video: "encodecraftError.noVideo" = "The file has no picture.";
        no_audio: "encodecraftError.noAudio" = "The file has no sound.";
        unsupported: template "encodecraftError.unsupported" = "Not supported: {detail}";
        hdr: "encodecraftError.hdr" = "This format cannot hold HDR video. H.265, AV1, ProRes, APV and DNxHR HQX can.";
        damaged: template "encodecraftError.damaged" = "The file is damaged: {detail}";
        setting: template "encodecraftError.setting" = "A setting does not fit: {detail}";
        encode: template "encodecraftError.encode" = "Converting failed: {detail}";
        io: template "encodecraftError.io" = "Reading or writing failed: {detail}";
        page: template "encodecraftError.page" = "The download failed: {detail}";
        page_empty: "encodecraftError.pageEmpty" = "This page has nothing that can be downloaded.";
        page_live: "encodecraftError.pageLive" = "This is a live stream. It can be downloaded once it is over.";
        no_tool: "encodecraftError.noTool" = "yt-dlp is missing. Choose Download from Link again to get it.";
        other: template "encodecraftError.other" = "Converting failed: {detail}";
    }
}
