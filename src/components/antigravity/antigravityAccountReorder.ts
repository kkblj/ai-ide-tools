import { arrayMove } from '@dnd-kit/sortable';

export interface ReorderableAccountLike {
  id: string;
}

/**
 * Computes the next persisted custom account order after dragging `activeId`
 * onto `overId`, starting from the full account list in its current visual
 * order so hidden/filtered/other-page accounts keep their relative positions.
 */
export function computeReorderedAccountIds<T extends ReorderableAccountLike>(
  orderedAllAccounts: readonly T[],
  activeId: string,
  overId: string,
): string[] | null {
  if (!activeId || !overId || activeId === overId) {
    return null;
  }

  const baseOrder: string[] = [];
  const seen = new Set<string>();
  for (const account of orderedAllAccounts) {
    if (!account.id || seen.has(account.id)) {
      continue;
    }
    seen.add(account.id);
    baseOrder.push(account.id);
  }

  const oldIndex = baseOrder.indexOf(activeId);
  const newIndex = baseOrder.indexOf(overId);
  if (oldIndex < 0 || newIndex < 0 || oldIndex === newIndex) {
    return null;
  }

  return arrayMove(baseOrder, oldIndex, newIndex);
}
