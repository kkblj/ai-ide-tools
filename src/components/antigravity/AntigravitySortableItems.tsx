import type { CSSProperties, ReactNode } from 'react';
import { useSortable } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { GripVertical } from 'lucide-react';

interface AntigravitySortableTableRowProps {
  id: string;
  className?: string;
  dragLabel: string;
  disabled?: boolean;
  children: ReactNode;
}

export function AntigravitySortableTableRow({
  id,
  className = '',
  dragLabel,
  disabled = false,
  children,
}: AntigravitySortableTableRowProps) {
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
    isOver,
  } = useSortable({ id, disabled });

  const style: CSSProperties = {
    transform: CSS.Transform.toString(transform),
    transition,
  };

  const mergedClassName = [
    className,
    isDragging ? 'is-dragging' : '',
    isOver && !isDragging ? 'is-drag-over' : '',
  ]
    .filter(Boolean)
    .join(' ');

  return (
    <tr ref={setNodeRef} style={style} className={mergedClassName}>
      <td className="ag-col-drag">
        <button
          type="button"
          className={`ag-drag-handle${disabled ? ' is-disabled' : ''}${isDragging ? ' is-dragging' : ''}`}
          title={dragLabel}
          aria-label={dragLabel}
          disabled={disabled}
          {...(!disabled ? attributes : {})}
          {...(!disabled ? listeners : {})}
        >
          <GripVertical size={15} aria-hidden="true" />
        </button>
      </td>
      {children}
    </tr>
  );
}

interface AntigravitySortableGridCardProps {
  id: string;
  className?: string;
  dragLabel: string;
  disabled?: boolean;
  renderContent: (dragHandle: ReactNode) => ReactNode;
}

export function AntigravitySortableGridCard({
  id,
  className = '',
  dragLabel,
  disabled = false,
  renderContent,
}: AntigravitySortableGridCardProps) {
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
    isOver,
  } = useSortable({ id, disabled });

  const style: CSSProperties = {
    transform: CSS.Transform.toString(transform),
    transition,
  };

  const mergedClassName = [
    className,
    isDragging ? 'is-dragging' : '',
    isOver && !isDragging ? 'is-drag-over' : '',
  ]
    .filter(Boolean)
    .join(' ');

  const dragHandle = (
    <button
      type="button"
      className={`ag-drag-handle is-card${disabled ? ' is-disabled' : ''}${isDragging ? ' is-dragging' : ''}`}
      title={dragLabel}
      aria-label={dragLabel}
      disabled={disabled}
      {...(!disabled ? attributes : {})}
      {...(!disabled ? listeners : {})}
    >
      <GripVertical size={14} aria-hidden="true" />
    </button>
  );

  return (
    <div ref={setNodeRef} style={style} className={mergedClassName}>
      {renderContent(dragHandle)}
    </div>
  );
}
