import React, {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { Play, Pause } from "lucide-react";

interface AudioPlayerProps {
  /** Audio source URL. If not provided, onLoadRequest must be provided. */
  src?: string;
  /** Called when play is clicked and no src is loaded yet. Should return the audio URL. */
  onLoadRequest?: () => Promise<string | null>;
  className?: string;
  autoPlay?: boolean;
  /** Called with the playback position (seconds) as it changes: while
   * playing (a few times a second), after a seek, and when it ends. */
  onTimeUpdate?: (seconds: number) => void;
}

/** Imperative control for callers that seek from elsewhere (a transcript). */
export interface AudioPlayerHandle {
  /** Jump to `seconds` and play, loading the audio first if needed. */
  playFrom: (seconds: number) => Promise<void>;
  /** Current playback position (seconds); 0 before anything is loaded. */
  currentTime: () => number;
  /** Whether audio is playing right now. */
  isPlaying: () => boolean;
  pause: () => void;
}

function AudioPlayerImpl(
  {
    src: initialSrc,
    onLoadRequest,
    className = "",
    autoPlay = false,
    onTimeUpdate,
  }: AudioPlayerProps,
  ref: React.ForwardedRef<AudioPlayerHandle>,
) {
  const { t } = useTranslation();
  const [isPlaying, setIsPlaying] = useState(false);
  const [duration, setDuration] = useState(0);
  const [currentTime, setCurrentTime] = useState(0);
  const [isDragging, setIsDragging] = useState(false);
  const [loadedSrc, setLoadedSrc] = useState<string | null>(initialSrc ?? null);
  const [isLoading, setIsLoading] = useState(false);

  const audioRef = useRef<HTMLAudioElement>(null);
  const src = loadedSrc;
  const animationRef = useRef<number>();
  const dragTimeRef = useRef<number>(0);
  // Position to start from once lazily loaded audio has its metadata.
  const pendingStartRef = useRef<number | null>(null);
  const onTimeUpdateRef = useRef(onTimeUpdate);
  onTimeUpdateRef.current = onTimeUpdate;

  // Use refs to avoid stale closures in animation loop
  const isPlayingRef = useRef(false);
  const isDraggingRef = useRef(false);

  // Keep refs in sync with state
  useEffect(() => {
    isPlayingRef.current = isPlaying;
  }, [isPlaying]);

  useEffect(() => {
    isDraggingRef.current = isDragging;
  }, [isDragging]);

  // Stable animation loop with no dependencies
  const tick = useCallback(() => {
    if (audioRef.current && !isDraggingRef.current) {
      const time = audioRef.current.currentTime;
      setCurrentTime(time);
    }

    if (isPlayingRef.current) {
      animationRef.current = requestAnimationFrame(tick);
    }
  }, []); // Empty dependency array is key!

  // Manage animation loop lifecycle
  useEffect(() => {
    if (isPlaying && !isDragging) {
      // Only start if not already running
      if (!animationRef.current) {
        animationRef.current = requestAnimationFrame(tick);
      }
    } else {
      // Stop animation loop
      if (animationRef.current) {
        cancelAnimationFrame(animationRef.current);
        animationRef.current = undefined;
      }
    }

    return () => {
      if (animationRef.current) {
        cancelAnimationFrame(animationRef.current);
        animationRef.current = undefined;
      }
    };
  }, [isPlaying, isDragging, tick]);

  // Audio event handlers
  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;

    const handleLoadedMetadata = () => {
      setDuration(audio.duration || 0);
      const start = pendingStartRef.current;
      pendingStartRef.current = null;
      if (start !== null) {
        audio.currentTime = start;
        setCurrentTime(start);
      } else {
        setCurrentTime(0);
      }
    };

    const handleEnded = () => {
      setIsPlaying(false);
      setCurrentTime(audio.duration || 0);
    };

    const handlePlay = () => setIsPlaying(true);
    const handlePause = () => setIsPlaying(false);
    const reportTime = () => onTimeUpdateRef.current?.(audio.currentTime);

    audio.addEventListener("loadedmetadata", handleLoadedMetadata);
    audio.addEventListener("ended", handleEnded);
    audio.addEventListener("play", handlePlay);
    audio.addEventListener("pause", handlePause);
    audio.addEventListener("timeupdate", reportTime);
    audio.addEventListener("seeked", reportTime);

    return () => {
      audio.removeEventListener("loadedmetadata", handleLoadedMetadata);
      audio.removeEventListener("ended", handleEnded);
      audio.removeEventListener("play", handlePlay);
      audio.removeEventListener("pause", handlePause);
      audio.removeEventListener("timeupdate", reportTime);
      audio.removeEventListener("seeked", reportTime);
    };
  }, []);

  // Auto-play when src becomes available (via onLoadRequest or autoPlay prop)
  const prevLoadedSrc = useRef<string | null>(null);
  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;

    // Play when loadedSrc changes from null to a value (lazy load case)
    if (loadedSrc && !prevLoadedSrc.current && onLoadRequest) {
      audio.play().catch((error) => {
        console.error("Auto-play failed:", error);
      });
    }
    // Or when autoPlay is set with initial src
    else if (autoPlay && initialSrc && !prevLoadedSrc.current) {
      audio.play().catch((error) => {
        console.error("Auto-play failed:", error);
      });
    }

    prevLoadedSrc.current = loadedSrc;
  }, [loadedSrc, autoPlay, initialSrc, onLoadRequest]);

  // Global drag handlers
  const handleMouseUp = useCallback(() => {
    if (isDragging) {
      setIsDragging(false);
      if (audioRef.current) {
        audioRef.current.currentTime = dragTimeRef.current;
        setCurrentTime(dragTimeRef.current);
      }
    }
  }, [isDragging]);

  useEffect(() => {
    if (isDragging) {
      document.addEventListener("mouseup", handleMouseUp);
      document.addEventListener("touchend", handleMouseUp);

      return () => {
        document.removeEventListener("mouseup", handleMouseUp);
        document.removeEventListener("touchend", handleMouseUp);
      };
    }
  }, [isDragging, handleMouseUp]);

  // Cleanup blob URLs on unmount
  useEffect(() => {
    return () => {
      if (loadedSrc?.startsWith("blob:")) {
        URL.revokeObjectURL(loadedSrc);
      }
    };
  }, [loadedSrc]);

  // Request the source on first play; playback then starts from the effect
  // watching loadedSrc.
  const loadSource = async () => {
    if (!onLoadRequest) return;
    setIsLoading(true);
    try {
      const newSrc = await onLoadRequest();
      if (newSrc) setLoadedSrc(newSrc);
      else pendingStartRef.current = null;
    } finally {
      setIsLoading(false);
    }
  };

  const togglePlay = async () => {
    const audio = audioRef.current;
    if (!audio) return;
    if (isLoading) return;

    try {
      if (isPlaying) {
        audio.pause();
      } else if (!src && onLoadRequest) {
        await loadSource();
      } else if (src) {
        await audio.play();
      }
    } catch (error) {
      console.error("Playback failed:", error);
    }
  };

  useImperativeHandle(ref, () => ({
    playFrom: async (seconds: number) => {
      const audio = audioRef.current;
      if (!audio || isLoading) return;
      const start = Math.max(0, seconds);
      try {
        if (!src) {
          pendingStartRef.current = start;
          await loadSource();
          return;
        }
        audio.currentTime = start;
        setCurrentTime(start);
        await audio.play();
      } catch (error) {
        console.error("Playback failed:", error);
      }
    },
    currentTime: () => audioRef.current?.currentTime ?? 0,
    isPlaying: () => {
      const audio = audioRef.current;
      return !!audio && !audio.paused && !audio.ended;
    },
    pause: () => audioRef.current?.pause(),
  }));

  const handleSeek = (e: React.ChangeEvent<HTMLInputElement>) => {
    const newTime = parseFloat(e.target.value);
    dragTimeRef.current = newTime;
    setCurrentTime(newTime);

    if (!isDragging && audioRef.current) {
      audioRef.current.currentTime = newTime;
    }
  };

  const handleSliderMouseDown = () => {
    setIsDragging(true);
  };

  const handleSliderTouchStart = () => {
    setIsDragging(true);
  };

  const formatTime = (time: number): string => {
    if (!isFinite(time)) return "0:00";

    const hours = Math.floor(time / 3600);
    const minutes = Math.floor((time % 3600) / 60);
    const seconds = Math.floor(time % 60)
      .toString()
      .padStart(2, "0");
    // Past one hour, h:mm:ss, the same as the transcript's timestamps.
    return hours > 0
      ? `${hours}:${minutes.toString().padStart(2, "0")}:${seconds}`
      : `${minutes}:${seconds}`;
  };

  // Fix playhead positioning with better edge case handling
  const getProgressPercent = (): number => {
    if (duration <= 0) return 0;

    // Handle the end case - if we're within 0.1 seconds of the end, show 100%
    if (duration - currentTime < 0.1) return 100;

    const percent = (currentTime / duration) * 100;
    return Math.min(100, Math.max(0, percent));
  };

  const progressPercent = getProgressPercent();
  // A range input fills from the leading edge, so the track does too.
  const fillTo = document.dir === "rtl" ? "left" : "right";

  return (
    <div className={`flex items-center gap-3 ${className}`}>
      {/* Recordings of speech: the transcript shown alongside is the text
          alternative, so there is no caption track. */}
      {/* eslint-disable-next-line jsx-a11y/media-has-caption */}
      <audio ref={audioRef} src={src ?? undefined} preload="metadata" />

      <button
        type="button"
        onClick={() => void togglePlay()}
        disabled={isLoading}
        className="grid h-7 w-7 shrink-0 place-items-center rounded-md transition-colors cursor-pointer text-text hover:text-logo-primary disabled:opacity-50 focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60"
        aria-label={isPlaying ? t("audioPlayer.pause") : t("audioPlayer.play")}
      >
        {isPlaying ? (
          <Pause width={20} height={20} fill="currentColor" />
        ) : (
          <Play width={20} height={20} fill="currentColor" />
        )}
      </button>

      <div className="flex min-w-0 flex-1 items-center gap-2">
        <span className="text-xs text-sub min-w-[30px] tabular-nums text-center">
          {formatTime(currentTime)}
        </span>

        <input
          type="range"
          aria-label={t("audioPlayer.seek")}
          min="0"
          max={duration || 0}
          step="0.01"
          value={currentTime}
          onChange={handleSeek}
          onMouseDown={handleSliderMouseDown}
          onTouchStart={handleSliderTouchStart}
          className={`min-w-0 flex-1 h-1 rounded-lg appearance-none cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/60 focus-visible:ring-offset-2 focus-visible:ring-offset-background ${progressPercent >= 99.5 ? "[&::-webkit-slider-thumb]:translate-x-0.5 [&::-moz-range-thumb]:translate-x-0.5" : ""}`}
          style={{
            background: `linear-gradient(to ${fillTo}, var(--color-logo-primary) 0%, var(--color-logo-primary) ${progressPercent}%, rgba(128, 128, 128, 0.2) ${progressPercent}%, rgba(128, 128, 128, 0.2) 100%)`,
          }}
        />

        <span className="text-xs text-sub min-w-[30px] tabular-nums text-center">
          {formatTime(duration)}
        </span>
      </div>
    </div>
  );
}

export const AudioPlayer = forwardRef<AudioPlayerHandle, AudioPlayerProps>(
  AudioPlayerImpl,
);
