export {};

declare global {
  interface TikTokLyteMediaFormat {
    id: string;
    label: string;
    width: number;
    height: number;
    bandwidth: number;
    codecs: string;
    ext: string;
    requiresMux?: boolean;
    videoUrl: string;
    audioUrl?: string | null;
    fallbackUrls: string[];
  }

  interface TikTokLyteMediaItem {
    index: number;
    kind: "video" | "image" | string;
    thumbnailUrl: string | null;
    formats: TikTokLyteMediaFormat[];
  }

  interface TikTokLyteInspectedPost {
    videoId: string;
    username: string;
    displayName: string;
    postUrl: string;
    createdAt: string;
    caption: string;
    musicTitle: string | null;
    musicAuthor: string | null;
    musicUrl: string | null;
    ffmpegAvailable: boolean;
    items: TikTokLyteMediaItem[];
  }

  interface TikTokLyteDownloadOutcome {
    savedPaths: string[];
    captionPath: string | null;
    metadataPath: string | null;
    subfolder: string | null;
    warning: string | null;
  }

  interface TikTokLyteDownloaderContext {
    url: string;
    payloadJson: string | null;
    itemIndex: number | null;
    itemHint: string | null;
    theme: string | null;
  }

  interface TikTokLyteNativeEvent<T = unknown> {
    event: string;
    id: number;
    payload: T;
  }

  type TikTokLyteUnlisten = () => void;

  interface TikTokLyteDownloaderProgress {
    phase?: "bytes" | "processing" | string;
    done?: number;
    speedBps?: number;
    message?: string;
    completed?: number;
    total?: number;
  }

  interface TiktokLyteTools {
    openDownloader?: (initialUrl: string | null, targetMedia: Element | null, stage: Element | null) => Promise<boolean> | boolean;
    probePostForDownloader?: (requestId: string, targetUrl: string, forceRefresh?: boolean) => Promise<boolean>;
  }

  // All webview/page globals are declared in one interface to avoid
  // fragmented Window augmentation across frontend entry points.
  interface Window {
    __TAURI__?: {
      core?: {
        invoke?: <T = unknown>(
          command: string,
          args?: Record<string, unknown>
        ) => Promise<T>;
      };
      event?: {
        listen?: <T = unknown>(
          event: string,
          handler: (event: TikTokLyteNativeEvent<T>) => void
        ) => Promise<TikTokLyteUnlisten>;
      };
    };
    __tiktoklyteLoadDownloaderContext?: () => Promise<void>;
    __tiktoklyteInjectEntryInstalled?: boolean;

    // TikTok's page-owned state is undocumented and changes independently.
    __UNIVERSAL_DATA_FOR_REHYDRATION__?: unknown;
    SIGI_STATE?: unknown;
    __INITIAL_STATE__?: unknown;

    __TAURI_INTERNALS__?: {
      invoke?: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
    };
    __ttnowFetchHooked?: boolean;
    __ttnowXhrHooked?: boolean;
    __ttnowPreviewH264GuardInstalled?: boolean;
    __tiktoklyteEngineStarted?: boolean;
    __tiktoklyte_is_dm: () => boolean;
    __tiktoklyteTools?: TiktokLyteTools;
    __tiktoklyteGetUserHandle?: () => string | null;
    __tiktoklyteActiveVideo: () => HTMLVideoElement | null;
    __tiktoklyteEnsureForegroundAudio: () => string;
    __tiktoklytePauseReport: () => string;
    __onWindowHidden: () => void;
    __resumeIfNeeded: () => void;
    __tiktoklyte_open: (url: string) => void;
    __tiktoklyte_typing: boolean;
    autoScrollEnabled: boolean;
    __tiktoklytePlaybackRate: number;
    _toastTimeout: number;
    showToast: (message: string) => void;
    toggleAutoScroll: () => boolean;
    scrollFeedBy: (deltaY: number) => void;
    pauseAllVideos: () => void;
    togglePlayPause: () => boolean;
    toggleMute: () => boolean;
    seekBy: (delta: number) => boolean;
    togglePip: () => boolean;
    setPlaybackRate: (rate: number) => boolean;
    captureFrame: () => void;
    copyCurrentUrl: () => void;
  }

  interface XMLHttpRequest {
    _ttnowUrl?: string | URL;
    _ttnowLoadBound?: boolean;
  }

  interface HTMLVideoElement {
    __ttnowGuardAbort?: AbortController | null;
    __ttnowGuardGen?: number;
    __ttnowGuardHost?: HTMLElement | null;
    __ttnowGuardSrc?: string;
    __ttnowGuardTimedOut?: boolean;
    __ttnowGuardTimer?: number;
  }
}
