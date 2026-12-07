import { EmptyState } from "../../components/ui";

export function CloudDirectLinks() {
  return (
    <EmptyState
      icon="tag"
      title="Direct links"
      body="Paste a direct archive URL and Cloud indexes it, checks its health and streams it through the same proxy as Drive media. Planned for P4."
    />
  );
}
