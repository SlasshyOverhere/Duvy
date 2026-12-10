import { useEffect, useRef } from "react";
import { useFocusTrap } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import { cloudEpisodeCode } from "../../lib/cloud/types";
import { formatTime } from "../../lib/format";

/**
 * The resume question for a Cloud title that was left partway through.
 *
 * Rendered by the Cloud views; the store holds the pending choice so the
 * dialog survives whichever row asked for it. Escape and the backdrop cancel,
 * Tab stays inside, and focus returns to the row that opened it.
 */
export function CloudResumeDialog() {
  const { resumeChoice, resumePlay, cancelResume } = useCloud();
  const open = resumeChoice !== null;
  const trap = useFocusTrap<HTMLDivElement>(open);
  const resumeRef = useRef<HTMLButtonElement | null>(null);
  const opener = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) return;
    opener.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    resumeRef.current?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      cancelResume();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      opener.current?.focus();
    };
  }, [open, cancelResume]);

  if (!resumeChoice) return null;

  const media = resumeChoice.media;
  const code = cloudEpisodeCode(media);
  const label = media.episodeTitle || media.title;
  const at = formatTime(resumeChoice.startAt, true);

  return (
    <div
      className="cloud-resume"
      onClick={(event) => {
        if (event.target === event.currentTarget) cancelResume();
      }}
    >
      <div
        ref={trap}
        className="cloud-resume-card"
        role="dialog"
        aria-modal="true"
        aria-labelledby="cloud-resume-title"
        aria-describedby="cloud-resume-body"
      >
        <p className="cloud-resume-kicker">Cloud playback</p>
        <h2 id="cloud-resume-title">{label}</h2>
        <p id="cloud-resume-body" className="cloud-resume-body">
          {code ? `${code} · ` : ""}
          You stopped at {at}. Pick up there, or start from the beginning.
        </p>
        <div className="cloud-resume-actions">
          <button
            ref={resumeRef}
            type="button"
            className="btn btn-primary"
            onClick={() => void resumePlay(false)}
          >
            Resume from {at}
          </button>
          <button
            type="button"
            className="btn btn-soft"
            onClick={() => void resumePlay(true)}
          >
            Start over
          </button>
          <button type="button" className="btn btn-text" onClick={cancelResume}>
            Cancel
          </button>
        </div>
      </div>
    </div>
  );
}
