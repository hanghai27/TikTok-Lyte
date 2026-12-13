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
    requiresMux: boolean;
    videoUrl: string;
    audioUrl: string | null;
    fallbackUrls: string[];
  }

  interface TikTokLyteMediaItem {
    index: number;
    kind: "video" | "image" | "gif" | string;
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
  }
}
