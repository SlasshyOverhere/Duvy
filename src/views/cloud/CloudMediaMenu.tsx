import { ContextMenu, type ContextAction } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import type { CloudMedia } from "../../lib/cloud/types";

/**
 * Right-click menu for one Cloud title, shared by the library grid and the
 * Home rows. Shows are opened, never deleted whole (episodes go one by one);
 * the delete itself always confirms in the store before touching Drive.
 */
export function CloudMediaMenu({
  media,
  x,
  y,
  onClose,
  onOpen,
  pinned,
  onTogglePin,
}: {
  media: CloudMedia;
  x: number;
  y: number;
  onClose: () => void;
  onOpen: (media: CloudMedia) => void;
  pinned?: boolean;
  onTogglePin?: (media: CloudMedia) => void;
}) {
  const { startDownload, deleteFromDrive } = useCloud();

  const actions: ContextAction[] = [
    {
      label: media.mediaType === "tvshow" ? "Open series" : "Open details",
      icon: "info",
      onSelect: () => onOpen(media),
    },
  ];
  if (media.cloudFileId) {
    actions.push({
      label: "Download",
      icon: "download",
      onSelect: () => void startDownload(media.id),
    });
  }
  if (onTogglePin) {
    actions.push({
      label: pinned ? "Unpin" : "Pin",
      icon: "star",
      onSelect: () => onTogglePin(media),
    });
  }
  if (media.cloudFileId && media.mediaType !== "tvshow") {
    actions.push({
      label: "Delete from Drive",
      icon: "trash",
      danger: true,
      onSelect: () => void deleteFromDrive(media),
    });
  }

  return <ContextMenu x={x} y={y} title={media.title} actions={actions} onClose={onClose} />;
}
