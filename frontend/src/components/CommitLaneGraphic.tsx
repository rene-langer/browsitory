import { useSyncExternalStore } from "react";
import type { CommitLayout } from "../lib/commitGraphLayout";
import type { LaneHover } from "../lib/laneHover";
import { laneColor } from "../lib/laneColors";

const LANE_WIDTH = 16;
const ROW_HEIGHT = 24;

function laneCenterX(lane: number): number {
  return lane * LANE_WIDTH + LANE_WIDTH / 2;
}

// Highlighting keys off the lane *segment* id, not the raw lane number — lane numbers get freed
// and reused by later, unrelated branches, and matching on the number alone would highlight
// those unrelated branches too whenever they land on the same reused lane.
function opacityFor(segmentId: number, hoveredSegmentId: number | null | undefined): number {
  return hoveredSegmentId == null || segmentId === hoveredSegmentId ? 1 : 0.25;
}

/**
 * Hollow node for the "Uncommitted changes" row: occupies the same lane column width as the
 * commit rows' graphic so the row's text lines up with commit summaries, and links down to the
 * first commit (HEAD) in that commit's lane.
 */
export function WorkingTreeLaneGraphic({ lane, totalLanes }: { lane: number; totalLanes: number }) {
  const x = laneCenterX(lane);
  return (
    <svg
      data-testid="working-tree-node"
      width={totalLanes * LANE_WIDTH}
      height={ROW_HEIGHT}
      aria-hidden="true"
      style={{ display: "block" }}
    >
      <line x1={x} y1={ROW_HEIGHT / 2} x2={x} y2={ROW_HEIGHT} stroke={laneColor(lane)} strokeWidth={2} strokeDasharray="3 2" />
      <circle cx={x} cy={ROW_HEIGHT / 2} r={4} fill="var(--color-bg)" stroke={laneColor(lane)} strokeWidth={2} />
    </svg>
  );
}

const NO_HOVER: LaneHover = { get: () => null, set: () => {}, subscribe: () => () => {} };
/** Stands for "another segment is hovered": every line of the row dims. */
const OTHER_SEGMENT = -1;

/** Whether `layout`'s row draws segment `segmentId`. */
function drawsSegment(layout: CommitLayout, segmentId: number): boolean {
  return (
    layout.laneSegmentId === segmentId ||
    layout.passThroughLanes.some((entry) => entry.segmentId === segmentId) ||
    layout.parentConnections.some((connection) => connection.segmentId === segmentId)
  );
}

export function CommitLaneGraphic({
  layout,
  totalLanes,
  hoveredSegmentId: hoveredProp,
  hover = NO_HOVER,
  stash = false,
}: {
  layout: CommitLayout;
  totalLanes: number;
  /** A stash's row (#1254): a hollow square, joined to its commit by a dashed line. */
  stash?: boolean;
  hoveredSegmentId?: number | null;
  /**
   * The graph's hovered segment (#837), read here: a hover changes only the rows whose look it
   * changes, without rendering the graph. `hoveredSegmentId`, when given, wins.
   */
  hover?: LaneHover;
}) {
  // The hovered segment as far as this row is concerned: none, one it draws, or another one
  // (everything dims). Moving between rows renders only the rows this changes for.
  const fromStore = useSyncExternalStore(hover.subscribe, () => {
    const segmentId = hover.get();
    if (segmentId === null) return null;
    return drawsSegment(layout, segmentId) ? segmentId : OTHER_SEGMENT;
  });
  const hoveredSegmentId = hoveredProp !== undefined ? hoveredProp : fromStore;
  const width = totalLanes * LANE_WIDTH;
  const midY = ROW_HEIGHT / 2;

  // This row's own lane, if something above is already waiting for this commit, only needs its
  // upper half drawn here — the lower half is whatever `connectionLines` below draws for it
  // (straight, diagonal, or nothing, depending on this commit's own parents). Splitting that
  // lower half off is fine because it always meets this row's own dot exactly at the seam,
  // which masks the hairline gap two independently-antialiased strokes can leave where they abut.
  const ownUpperLine = layout.passThroughLanes.some(
    (entry) => entry.segmentId === layout.laneSegmentId,
  ) ? (
    <line
      key="up-own"
      x1={laneCenterX(layout.lane)}
      y1={0}
      x2={laneCenterX(layout.lane)}
      y2={midY}
      stroke={laneColor(layout.lane)}
      strokeWidth={2}
      opacity={opacityFor(layout.laneSegmentId, hoveredSegmentId)}
    />
  ) : null;

  // Every OTHER pass-through lane is just passing straight through this row, untouched by
  // whatever this commit's own connections do — draw it as a single line spanning the full row
  // height rather than splitting it at the midpoint. Nothing sits on top of that seam to mask
  // it (unlike the own-lane case above), so a split there is a visible rendering gap.
  const otherPassThroughLines = layout.passThroughLanes
    .filter((entry) => entry.segmentId !== layout.laneSegmentId)
    .map((entry) => (
      <line
        key={`through-${entry.lane}`}
        x1={laneCenterX(entry.lane)}
        y1={0}
        x2={laneCenterX(entry.lane)}
        y2={ROW_HEIGHT}
        stroke={laneColor(entry.lane)}
        strokeWidth={2}
        opacity={opacityFor(entry.segmentId, hoveredSegmentId)}
      />
    ));

  const connectionLines = layout.parentConnections.map((conn) => (
    <line
      key={`down-${conn.lane}`}
      x1={laneCenterX(layout.lane)}
      y1={midY}
      x2={laneCenterX(conn.lane)}
      y2={ROW_HEIGHT}
      stroke={laneColor(conn.lane)}
      strokeWidth={2}
      opacity={opacityFor(conn.segmentId, hoveredSegmentId)}
      strokeDasharray={stash ? "3 2" : undefined}
    />
  ));

  // A merge whose other parent isn't in the list (the side branch of an isolated branch, or a
  // parent past the loaded page) gets a short dashed stub ending in a small open ring, toward
  // where a merged branch's lane would come in, instead of a lane to nowhere. It stays inside
  // this lane's own column, so it never touches a neighbouring lane.
  const ownX = laneCenterX(layout.lane);
  const hiddenParentStub =
    layout.hiddenParentIds.length > 0 ? (
      <g
        key="hidden-parent"
        data-testid="hidden-parent-stub"
        stroke={laneColor(layout.lane)}
        strokeWidth={1.5}
        fill="none"
        opacity={opacityFor(layout.laneSegmentId, hoveredSegmentId)}
      >
        <title>Merged from a branch not shown in this view</title>
        <line x1={ownX} y1={midY} x2={ownX + 5} y2={midY + 6} strokeDasharray="2 1.5" />
        <circle cx={ownX + 5.5} cy={midY + 7.5} r={1.75} fill="var(--color-bg)" />
      </g>
    ) : null;

  return (
    <svg
      width={width}
      height="100%"
      viewBox={`0 0 ${width} ${ROW_HEIGHT}`}
      preserveAspectRatio="none"
      style={{ flexShrink: 0 }}
    >
      {otherPassThroughLines}
      {ownUpperLine}
      {connectionLines}
      {hiddenParentStub}
      {stash ? (
        <rect
          data-testid="stash-node"
          x={laneCenterX(layout.lane) - 3.5}
          y={midY - 3.5}
          width={7}
          height={7}
          rx={1}
          fill="var(--color-bg)"
          stroke={laneColor(layout.lane)}
          strokeWidth={2}
          opacity={opacityFor(layout.laneSegmentId, hoveredSegmentId)}
        />
      ) : (
        <circle
          cx={laneCenterX(layout.lane)}
          cy={midY}
          r={4}
          fill={laneColor(layout.lane)}
          opacity={opacityFor(layout.laneSegmentId, hoveredSegmentId)}
        />
      )}
    </svg>
  );
}
