import { useMemo, useRef, useState } from "react";
import { Button, EmptyState, Icon, IconButton } from "../../components/ui";
import {
  CLOUD_COLLECTION_FIELDS,
  MAX_RULES_PER_COLLECTION,
  OPERATOR_LABELS,
  collectionFieldSpec,
  collectionRuleSummary,
  defaultCollectionRule,
  matchCollectionRules,
  newCollectionId,
  retargetCollectionRule,
  type CloudCollection,
  type CloudCollectionField,
  type CloudCollectionOperator,
  type CloudCollectionRule,
} from "../../lib/cloud/collections";
import { cloudMediaKey, type CloudMedia } from "../../lib/cloud/types";

interface RuleRowProps {
  rule: CloudCollectionRule;
  index: number;
  onChange: (rule: CloudCollectionRule) => void;
  onRemove: () => void;
}

function RuleRow({ rule, index, onChange, onRemove }: RuleRowProps) {
  const spec = collectionFieldSpec(rule.field);

  return (
    <div className="cloud-rule">
      <select
        className="cloud-rule-select"
        aria-label={`Rule ${index + 1} field`}
        value={rule.field}
        onChange={(event) =>
          onChange(retargetCollectionRule(rule, event.target.value as CloudCollectionField))
        }
      >
        {CLOUD_COLLECTION_FIELDS.map((option) => (
          <option key={option.field} value={option.field}>
            {option.label}
          </option>
        ))}
      </select>

      <select
        className="cloud-rule-select"
        aria-label={`Rule ${index + 1} operator`}
        value={rule.operator}
        onChange={(event) =>
          onChange({ ...rule, operator: event.target.value as CloudCollectionOperator })
        }
      >
        {spec.operators.map((operator) => (
          <option key={operator} value={operator}>
            {OPERATOR_LABELS[operator]}
          </option>
        ))}
      </select>

      {spec.options ? (
        <select
          className="cloud-rule-select"
          aria-label={`Rule ${index + 1} value`}
          value={rule.value}
          onChange={(event) => onChange({ ...rule, value: event.target.value })}
        >
          {spec.options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
      ) : (
        <input
          className="cloud-rule-value"
          aria-label={`Rule ${index + 1} value`}
          type={spec.kind === "number" ? "number" : "text"}
          inputMode={spec.kind === "number" ? "numeric" : undefined}
          placeholder={spec.placeholder ?? "value"}
          value={rule.value}
          onChange={(event) => onChange({ ...rule, value: event.target.value })}
        />
      )}

      <IconButton icon="x" label="Remove rule" onClick={onRemove} />
    </div>
  );
}

export interface CloudCollectionsProps {
  library: readonly CloudMedia[];
  collections: readonly CloudCollection[];
  activeId: string | null;
  onChange: (next: CloudCollection[]) => void;
  onActivate: (id: string | null) => void;
  onOpenMedia: (media: CloudMedia) => void;
}

export function CloudCollections({
  library,
  collections,
  activeId,
  onChange,
  onActivate,
  onOpenMedia,
}: CloudCollectionsProps) {
  const [editing, setEditing] = useState<CloudCollection | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const deleteOpener = useRef<HTMLElement | null>(null);

  // One pass per collection so every row shows its live match count and preview.
  const matches = useMemo(() => {
    const map = new Map<string, CloudMedia[]>();
    for (const collection of collections) {
      map.set(
        collection.id,
        library.filter((media) => matchCollectionRules(media, collection.rules)),
      );
    }
    return map;
  }, [collections, library]);

  const startCreate = () => {
    setConfirmId(null);
    setEditing({
      id: "",
      name: "",
      rules: [defaultCollectionRule()],
      createdAt: Date.now(),
    });
  };

  const startEdit = (collection: CloudCollection) => {
    setConfirmId(null);
    setEditing({ ...collection, rules: collection.rules.map((rule) => ({ ...rule })) });
  };

  const save = () => {
    if (!editing) return;
    const name = editing.name.trim();
    if (!name || editing.rules.length === 0) return;
    const saved: CloudCollection = {
      ...editing,
      id: editing.id || newCollectionId(),
      name,
      createdAt: editing.createdAt || Date.now(),
    };
    const exists = collections.some((collection) => collection.id === saved.id);
    onChange(
      exists
        ? collections.map((collection) => (collection.id === saved.id ? saved : collection))
        : [saved, ...collections],
    );
    setEditing(null);
  };

  const remove = (id: string) => {
    onChange(collections.filter((collection) => collection.id !== id));
    if (activeId === id) onActivate(null);
    setConfirmId(null);
    if (editing?.id === id) setEditing(null);
  };

  const updateRule = (index: number, rule: CloudCollectionRule) => {
    if (!editing) return;
    setEditing({
      ...editing,
      rules: editing.rules.map((current, at) => (at === index ? rule : current)),
    });
  };

  const addRule = () => {
    if (!editing || editing.rules.length >= MAX_RULES_PER_COLLECTION) return;
    setEditing({ ...editing, rules: [...editing.rules, defaultCollectionRule()] });
  };

  const removeRule = (index: number) => {
    if (!editing) return;
    setEditing({ ...editing, rules: editing.rules.filter((_, at) => at !== index) });
  };

  const canSave = Boolean(editing && editing.name.trim() && editing.rules.length > 0);

  return (
    <div className="cloud-collections">
      <div className="cloud-collections-head">
        <div className="cloud-collections-copy">
          <h2>Smart collections</h2>
          <p>Save a rule set once and the Cloud library narrows to it.</p>
        </div>
        {editing ? null : (
          <Button variant="primary" icon="plus" onClick={startCreate}>
            New collection
          </Button>
        )}
      </div>

      {editing ? (
        <form
          className="cloud-collection-editor"
          onSubmit={(event) => {
            event.preventDefault();
            save();
          }}
        >
          <div className="cloud-collection-editor-head">
            <h3>{editing.id ? "Edit collection" : "New collection"}</h3>
            <IconButton icon="x" label="Close the collection editor" onClick={() => setEditing(null)} />
          </div>

          <label className="cloud-collection-name">
            <span>Name</span>
            <input
              type="text"
              maxLength={80}
              placeholder="e.g. Unwatched movies"
              value={editing.name}
              onChange={(event) => setEditing({ ...editing, name: event.target.value })}
              autoFocus
            />
          </label>

          <div className="cloud-rule-list">
            <span className="cloud-rule-legend">Rules (all must match)</span>
            {editing.rules.map((rule, index) => (
              <RuleRow
                key={index}
                rule={rule}
                index={index}
                onChange={(next) => updateRule(index, next)}
                onRemove={() => removeRule(index)}
              />
            ))}
            {editing.rules.length === 0 ? (
              <p className="cloud-rule-empty">No rules yet. Add one to make this collection match something.</p>
            ) : null}
          </div>

          <div className="cloud-collection-editor-actions">
            <Button
              variant="ghost"
              icon="plus"
              onClick={addRule}
              disabled={editing.rules.length >= MAX_RULES_PER_COLLECTION}
            >
              Add rule
            </Button>
            <Button variant="primary" type="submit" disabled={!canSave}>
              {editing.id ? "Save changes" : "Create collection"}
            </Button>
            <Button variant="text" onClick={() => setEditing(null)}>
              Cancel
            </Button>
          </div>
        </form>
      ) : null}

      {!editing && collections.length === 0 ? (
        <EmptyState
          icon="tag"
          title="No collections yet"
          body="A collection is a saved filter: unwatched movies, 4K-sized episodes, anything you can describe with rules."
          action={
            <Button variant="primary" icon="plus" onClick={startCreate}>
              Create your first collection
            </Button>
          }
        />
      ) : null}

      {!editing && collections.length > 0 ? (
        <ul className="cloud-collection-list">
          {collections.map((collection) => {
            const matched = matches.get(collection.id) ?? [];
            const active = activeId === collection.id;
            return (
              <li className={`cloud-collection${active ? " is-active" : ""}`} key={collection.id}>
                <div className="cloud-collection-head">
                  <div className="cloud-collection-title">
                    <Icon name="tag" size={15} />
                    <div>
                      <h3>{collection.name}</h3>
                      <p>
                        {matched.length.toLocaleString()} title{matched.length === 1 ? "" : "s"}
                        {" · "}
                        {collection.rules.length} rule{collection.rules.length === 1 ? "" : "s"}
                      </p>
                    </div>
                  </div>
                  <div className="cloud-collection-actions">
                    <Button
                      variant={active ? "soft" : "ghost"}
                      icon="library"
                      onClick={() => onActivate(active ? null : collection.id)}
                    >
                      {active ? "Showing" : "Show"}
                    </Button>
                    <Button variant="ghost" icon="sliders" onClick={() => startEdit(collection)}>
                      Edit
                    </Button>
                    {confirmId === collection.id ? (
                      <>
                        <Button variant="danger" onClick={() => remove(collection.id)}>
                          Delete
                        </Button>
                        <Button
                          variant="text"
                          autoFocus
                          onClick={() => {
                            setConfirmId(null);
                            requestAnimationFrame(() => deleteOpener.current?.focus());
                          }}
                        >
                          Cancel
                        </Button>
                      </>
                    ) : (
                      <IconButton
                        className="danger"
                        icon="trash"
                        label={`Delete ${collection.name}`}
                        onClick={(event) => {
                          deleteOpener.current = event.currentTarget;
                          setConfirmId(collection.id);
                        }}
                      />
                    )}
                  </div>
                </div>

                <p className="cloud-collection-rules">
                  {collection.rules.map(collectionRuleSummary).join(" · ") || "No rules"}
                </p>

                <div className="cloud-collection-preview">
                  {matched.length === 0 ? (
                    <span className="cloud-collection-preview-empty">No matching titles</span>
                  ) : (
                    matched.slice(0, 5).map((media) => (
                      <button
                        type="button"
                        className="cloud-collection-preview-item"
                        key={cloudMediaKey(media)}
                        onClick={() => onOpenMedia(media)}
                      >
                        {media.title}
                      </button>
                    ))
                  )}
                  {matched.length > 5 ? (
                    <span className="cloud-collection-preview-more">
                      +{matched.length - 5} more
                    </span>
                  ) : null}
                </div>
              </li>
            );
          })}
        </ul>
      ) : null}
    </div>
  );
}
