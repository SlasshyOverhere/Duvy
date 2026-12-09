import { ContextMenu, type ContextAction } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import type { CloudMedia } from "../../lib/cloud/types";

/**
 * Right-click menu for one Cloud title, shared by the library grid and the
 * Home rows. Shows open the episode-selection delete modal; single titles
 * confirm inline. Either way the store confirms before touching Drive.
 */
export function CloudMediaMenu({
  media,
  x,
  y,
  onClose,
  onOpen,
  pinned,
  onTogglePin,
  onDeleteShow,
}: {
  media: CloudMedia;
  x: number;
  y: number;
  onClose: () => void;
  onOpen: (media: CloudMedia) => void;
  pinned?: boolean;
  onTogglePin?: (media: CloudMedia) => void;
  onDeleteShow?: (media: CloudMedia) => void;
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
  if (media.mediaType === "tvshow") {
    if (onDeleteShow) {
      actions.push({
        label: "Delete from Drive",
        icon: "trash",
        danger: true,
        onSelect: () => onDeleteShow(media),
      });
    }
  } else if (media.cloudFileId) {
    actions.push({
      label: "Delete from Drive",
      icon: "trash",
      danger: true,
      onSelect: () => void deleteFromDrive(media),
    });
  }

  return <ContextMenu x={x} y={y} title={media.title} actions={actions} onClose={onClose} />;
}
