import { memo } from "react";
import { useBreakdown } from "../hooks/useBreakdown";
import { useUnexplained } from "../hooks/useUnexplained";
import type { Card } from "../types";
import StorageDetail from "./StorageDetail";
import Unexplained from "./Unexplained";

interface Props {
  cards: Card[] | null;
  onReclaim: (card: Card) => void;
  locked: boolean;
}

/**
 * Owns the storage detail state, so the walk's updates re-render this
 * section only, never the reclaim cards and overview around it.
 */
function StorageDetailPanel({ cards, onReclaim, locked }: Props) {
  const b = useBreakdown(cards);
  // Kept cards may be old: what they cover is asked of the live scan only.
  const unexplained = useUnexplained(locked ? null : cards, b.finished);
  return (
    <>
      <StorageDetail
        screen={b.screen}
        onOpen={b.open}
        onUp={b.up}
        links={b.links}
        onReclaim={onReclaim}
        onFullDiskAccess={b.openFullDiskAccess}
        locked={locked}
      />
      {unexplained && <Unexplained report={unexplained} />}
    </>
  );
}

export default memo(StorageDetailPanel);
