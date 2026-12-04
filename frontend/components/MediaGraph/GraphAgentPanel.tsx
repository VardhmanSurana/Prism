/**
 * GraphAgentPanel — media-graph M3, spec §4.4/§4.6.
 *
 * The right rail the graph view shares space with: a clean conversation stream,
 * session management, and a ChatInput-compatible send path that talks to
 * `POST /agent/chat` directly. The M2 focus contract flows through here: a
 * tolerant NDJSON parser folds `progress`/`result` lines, and any `result`
 * chunk carrying `clusters` hydrates the media-graph store (§4.6 first bullet).
 *
 * Deliberate M4 boundary: NO edit to `AgentView.tsx`/`useAgentView.ts` (its
 * grid + store is untouched); the send call carries `active_cluster_id`
 * alongside `session_id` — the server ignores the extra field today, M4
 * wires the referent injection server-side.
 */
import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Sparkles,
  PanelRightClose,
  Plus,
  History,
  ArrowLeft,
  MessageSquare,
  Edit2,
  Trash2,
  Check,
  X,
  Loader2,
  Network,
} from 'lucide-react';

import { SessionItem } from '../AgentView/types';
import { ChatInput } from '../AgentView/ChatInput';
import { API_BASE } from '../../constants';
import { useMediaGraphStore } from '../../store/mediaGraphStore';
import { AgentResultChunk, Photo, WireGraphContext } from './types';

interface PanelMessage {
  role: 'user' | 'assistant';
  content: string;
  /** Count only — full grids live in the agent view / graph canvas. */
  photoCount?: number;
}

const STARTER_PROMPTS = [
  { label: '📅 Photos from this year', query: 'photos from 2026' },
  { label: '★ My favorite photos', query: 'show my favorite photos' },
  { label: '🌅 Nature and landscapes', query: 'photos of nature and landscapes' },
  { label: '🖼️ Show all my media', query: 'show all my photos' },
];

/**
 * parseNdjsonChunk - The tolerant fold of one stream line into panel state.
 * Legacy streams (no `clusters`) behave exactly as they did pre-M3: text and
 * photos are appended, the graph store is untouched. Returns the parsed
 * object so the caller can pass result chunks to the store.
 */
export function parseNdjsonChunk(line: string): unknown | null {
  if (!line.trim()) return null;
  try {
    return JSON.parse(line);
  } catch {
    return null; // partial line / malformed: skip, never throw (§6)
  }
}

/** Result-shape check: exactly the §3.6 admission rule. */
export const isResultChunk = (data: unknown): data is AgentResultChunk => {
  return (
    typeof data === 'object' &&
    data !== null &&
    (data as { type?: unknown }).type === 'result' &&
    Array.isArray((data as { clusters?: unknown }).clusters)
  );
};

/** graph_context message payload shape (M4 reseed — hydrate path, §3.6). */
export const isGraphContext = (data: unknown): data is WireGraphContext => {
  const obj = data as { v?: unknown; clusters?: unknown };
  return (
    typeof obj === 'object' &&
    obj !== null &&
    obj.v === 1 &&
    Array.isArray(obj.clusters)
  );
};

interface GraphAgentPanelProps {
  open: boolean;
  onToggle: () => void;
}

/**
 * GraphAgentPanel - Collapsible right rail companion chat window.
 */
export const GraphAgentPanel: React.FC<GraphAgentPanelProps> = ({ open, onToggle }) => {
  const [sessions, setSessions] = useState<SessionItem[]>([]);
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [showHistory, setShowHistory] = useState(false);
  const [editingSessionId, setEditingSessionId] = useState<string | null>(null);
  const [editTitle, setEditTitle] = useState('');
  const [deletingSessionId, setDeletingSessionId] = useState<string | null>(null);

  const [messages, setMessages] = useState<PanelMessage[]>([]);
  const [input, setInput] = useState('');
  const [sending, setSending] = useState(false);
  const busy = useMediaGraphStore((s) => s.busy);
  const hydrateFromResult = useMediaGraphStore((s) => s.hydrateFromResult);
  const setSessionId = useMediaGraphStore((s) => s.setSessionId);
  const activeClusterId = useMediaGraphStore((s) => s.activeClusterId);
  const clearFocus = useMediaGraphStore((s) => s.clearFocus);
  const scrollRef = useRef<HTMLDivElement>(null);
  const railRef = useRef<HTMLDivElement>(null);

  const refreshSessions = useCallback(async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/agent/sessions`);
      if (res.ok) setSessions(await res.json());
    } catch {
      // Offline / gated: the panel still works without a session list.
    }
  }, []);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- refreshSessions resolves asynchronously into state, not synchronously
    if (open) void refreshSessions();
  }, [open, refreshSessions]);

  useEffect(() => {
    scrollRef.current?.scrollTo({ top: scrollRef.current.scrollHeight, behavior: 'smooth' });
  }, [messages, sending]);

  /**
   * selectSession - Loads a past session and re-seeds the graph from any
   * message carrying `graph_context` (spec §4.6 bullet 2; hydrations issued
   * in chronological order — the latest cluster list wins). Absent context
   * leaves the store untouched.
   */
  const selectSession = useCallback(
    async (id: string) => {
      setActiveSessionId(id);
      setSessionId(id);
      setShowHistory(false);
      try {
        const res = await fetch(`${API_BASE}/api/v1/agent/sessions/${id}`);
        if (!res.ok) return;
        const data = await res.json();
        const loaded: PanelMessage[] = [];
        let graphContexts = 0;
        for (const m of data.messages ?? []) {
          loaded.push({
            role: m.role === 'user' ? 'user' : 'assistant',
            content: m.content ?? '',
            photoCount: Array.isArray(m.photos) ? m.photos.length : 0,
          });
          if (m.graph_context) {
            graphContexts += 1;
            hydrateFromResult(m.graph_context);
          }
        }
        if (graphContexts === 0) clearFocus(); // no graph in this conversation
        setMessages(loaded.length > 0 ? loaded : [{ role: 'assistant', content: 'No messages in this session yet.' }]);
      } catch {
        // Leniency: failed loads render the panel, not an error page.
      }
    },
    [hydrateFromResult, setSessionId, clearFocus]
  );

  /**
   * createSession - POSTs the empty session shell (same endpoint the agent
   * view uses) and selects it so the next send carries a stable session id.
   */
  const createSession = useCallback(async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/agent/sessions`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ title: 'New Chat' }),
      });
      if (!res.ok) return;
      const created = await res.json();
      const key = created.uuid || created.id;
      if (typeof key === 'string') {
        setActiveSessionId(key);
        setSessionId(key);
      }
      setMessages([]);
      setShowHistory(false);
      await refreshSessions();
    } catch {
      // The next send will still work — chat creates server state lazily.
    }
  }, [refreshSessions, setSessionId]);

  const renameSession = useCallback(async (id: string, title: string) => {
    try {
      await fetch(`${API_BASE}/api/v1/agent/sessions/${id}`, {
        method: 'PATCH',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ title }),
      });
      await refreshSessions();
      setEditingSessionId(null);
      setEditTitle('');
    } catch {
      // Silent, as the agent view treats rename failures too.
    }
  }, [refreshSessions]);

  const deleteSession = useCallback(async (id: string) => {
    try {
      await fetch(`${API_BASE}/api/v1/agent/sessions/${id}`, { method: 'DELETE' });
      await refreshSessions();
      if (activeSessionId === id) {
        setActiveSessionId(null);
        setSessionId(null);
        setMessages([]);
        clearFocus();
      }
      setDeletingSessionId(null);
    } catch {
      // Silent.
    }
  }, [refreshSessions, activeSessionId, setSessionId, clearFocus]);

  /**
   * handleSend - ChatInput send path (M4 owns focus injection; today the
   * payload carries session_id + active_cluster_id as a harmless extra).
   * Streams NDJSON with a tolerant local parse; result-with-clusters
   * hydrates the graph store; every other behaviour is unchanged.
   */
  const handleSend = useCallback(
    async (text?: string) => {
      const query = (text ?? input).trim();
      if (!query || sending) return;
      setInput('');
      setSending(true);
      setMessages((prev) => [...prev, { role: 'user', content: query }]);

      let targetSessionId = activeSessionId;
      if (!targetSessionId) {
        try {
          const createRes = await fetch(`${API_BASE}/api/v1/agent/sessions`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ title: query.slice(0, 40) }),
          });
          if (createRes.ok) {
            const sessionData = await createRes.json();
            if (sessionData?.uuid) {
              targetSessionId = sessionData.uuid;
              setActiveSessionId(targetSessionId);
              setSessionId(targetSessionId);
            }
          }
        } catch {
          // Proceed with undefined session_id if offline/error
        }
      }

      try {
        const response = await fetch(`${API_BASE}/api/v1/agent/chat`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            message: query,
            // persisted only in-memory (D9); the server creates rows by uuid
            session_id: targetSessionId ?? undefined,
            // M4 referent injection hint
            active_cluster_id: activeClusterId ?? undefined,
          }),
        });
        const reader = response.body?.getReader();
        if (!reader) throw new Error('stream unavailable');
        const decoder = new TextDecoder();
        let buffer = '';
        let assistantText = '';
        let photoCount = 0;
        while (true) {
          const { value, done } = await reader.read();
          if (done) break;
          buffer += decoder.decode(value, { stream: true });
          const lines = buffer.split('\n');
          buffer = lines.pop() || '';
          for (const line of lines) {
            const data = parseNdjsonChunk(line);
            if (!data) continue;
            if ((data as { type?: string }).type === 'progress') continue;
            if (typeof data === 'object' && (data as { type?: unknown }).type === 'result') {
              const res = data as { text?: string; photos?: Photo[]; clusters?: unknown };
              if (res.text) {
                assistantText += res.text + '\n';
              }
              if (Array.isArray(res.photos)) {
                photoCount = Math.max(photoCount, res.photos.length);
              }
              if (isResultChunk(data)) {
                hydrateFromResult(data);
              }
            } else if (isGraphContext(data)) {
              hydrateFromResult(data);
            }
          }
        }
        if (buffer.trim()) {
          const data = parseNdjsonChunk(buffer);
          if (data && typeof data === 'object' && (data as { type?: unknown }).type === 'result') {
            const res = data as { text?: string; photos?: Photo[]; clusters?: unknown };
            if (res.text) {
              assistantText += res.text + '\n';
            }
            if (Array.isArray(res.photos)) {
              photoCount = Math.max(photoCount, res.photos.length);
            }
            if (isResultChunk(data)) {
              hydrateFromResult(data);
            }
          }
        }
        const trimmed = assistantText.trim();
        setMessages((prev) => [
          ...prev,
          {
            role: 'assistant',
            content:
              trimmed ||
              (photoCount > 0
                ? `Found ${photoCount} photos matching your search.`
                : 'No matching photos found in your library. Try a different query or date range.'),
            photoCount,
          },
        ]);
        await refreshSessions();
      } catch {
        setMessages((prev) => [
          ...prev,
          { role: 'assistant', content: 'The assistant stream failed — please try again.' },
        ]);
      } finally {
        setSending(false);
      }
    },
    [input, sending, activeSessionId, activeClusterId, hydrateFromResult, refreshSessions, setSessionId]
  );

  if (!open) {
    return null;
  }

  const activeSession = sessions.find((s) => s.id === activeSessionId);

  return (
    <aside
      ref={railRef}
      className="flex h-full w-[360px] shrink-0 flex-col border-l border-[#242220] bg-[#161413] select-none text-stone-200 relative"
      aria-label="Graph agent panel"
    >
      {/* ── HEADER ── */}
      {showHistory ? (
        <div className="flex h-13 items-center justify-between border-b border-[#242220] px-3.5 bg-[#1a1817]/80 shrink-0">
          <button
            type="button"
            onClick={() => setShowHistory(false)}
            className="flex items-center gap-1.5 rounded-lg px-2 py-1 text-xs font-medium text-[#998f8a] hover:text-white hover:bg-white/5 transition-colors cursor-pointer"
          >
            <ArrowLeft size={14} />
            <span>Back to Chat</span>
          </button>
          <button
            type="button"
            onClick={() => void createSession()}
            className="flex items-center gap-1 rounded-lg border border-white/10 bg-white/5 px-2.5 py-1 text-xs font-medium text-[#f5f0ed] hover:bg-white/10 hover:text-white transition-colors cursor-pointer shadow-sm"
          >
            <Plus size={13} className="text-[#FCBC00]" />
            <span>New Chat</span>
          </button>
        </div>
      ) : (
        <div className="flex h-13 items-center justify-between border-b border-[#242220] px-3.5 bg-[#1a1817]/80 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <div className="flex h-6 w-6 items-center justify-center rounded-md border border-[#FCBC00]/30 bg-[#FCBC00]/10 text-[#FCBC00] shrink-0">
              <Sparkles size={13} />
            </div>
            <div className="flex flex-col min-w-0">
              <span className="text-xs font-semibold tracking-wide text-[#f5f0ed] truncate">
                Prism Assistant
              </span>
              <span className="text-[10px] text-[#998f8a] uppercase tracking-wider font-medium">
                Media Graph
              </span>
            </div>
          </div>

          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => void createSession()}
              className="p-1.5 rounded-lg text-[#998f8a] hover:text-white hover:bg-white/10 transition-colors cursor-pointer"
              title="Start a new chat session"
              aria-label="New chat"
            >
              <Plus size={15} />
            </button>
            <button
              type="button"
              onClick={() => setShowHistory(true)}
              className="p-1.5 rounded-lg text-[#998f8a] hover:text-white hover:bg-white/10 transition-colors cursor-pointer relative"
              title="View chat history"
              aria-label="Chat history"
            >
              <History size={15} />
              {sessions.length > 0 && (
                <span className="absolute top-1 right-1 h-1.5 w-1.5 rounded-full bg-[#FCBC00]" />
              )}
            </button>
            <button
              type="button"
              onClick={onToggle}
              className="p-1.5 rounded-lg text-[#998f8a] hover:text-white hover:bg-white/10 transition-colors cursor-pointer ml-0.5"
              title="Collapse panel"
              aria-label="Collapse graph agent panel"
            >
              <PanelRightClose size={15} />
            </button>
          </div>
        </div>
      )}

      {/* ── SESSION HISTORY DRAWER / VIEW ── */}
      {showHistory ? (
        <div className="flex-1 overflow-y-auto custom-scrollbar p-3 space-y-1.5">
          <div className="px-1.5 pb-1 flex items-center justify-between text-[11px] font-medium text-[#998f8a]">
            <span>Past Conversations ({sessions.length})</span>
          </div>

          {sessions.length === 0 ? (
            <div className="py-12 text-center text-xs text-[#998f8a]">
              <MessageSquare size={24} className="mx-auto mb-2 opacity-30" />
              <p>No saved conversations yet.</p>
              <button
                type="button"
                onClick={() => void createSession()}
                className="mt-3 inline-flex items-center gap-1 rounded-lg border border-white/10 bg-white/5 px-3 py-1.5 text-xs font-medium text-white hover:bg-white/10 transition-colors cursor-pointer"
              >
                <Plus size={13} />
                <span>Start your first chat</span>
              </button>
            </div>
          ) : (
            sessions.map((session) => {
              const isActive = session.id === activeSessionId;
              const isEditing = editingSessionId === session.id;
              const isDeleting = deletingSessionId === session.id;

              return (
                <div
                  key={session.id}
                  onClick={() => !isEditing && void selectSession(session.id)}
                  className={`group relative flex items-center justify-between gap-2 rounded-xl p-2.5 text-xs transition-colors cursor-pointer border ${
                    isActive
                      ? 'border-[#FCBC00]/40 bg-[#24211e] text-white shadow-sm'
                      : 'border-white/5 bg-[#1a1817] text-stone-300 hover:border-white/10 hover:bg-[#201d1b]'
                  }`}
                >
                  <div className="flex items-center gap-2.5 min-w-0 flex-1">
                    <MessageSquare
                      size={14}
                      className={isActive ? 'text-[#FCBC00] shrink-0' : 'text-[#7e7672] shrink-0'}
                    />
                    {isEditing ? (
                      <input
                        type="text"
                        value={editTitle}
                        onChange={(e) => setEditTitle(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') void renameSession(session.id, editTitle);
                          if (e.key === 'Escape') setEditingSessionId(null);
                        }}
                        autoFocus
                        onClick={(e) => e.stopPropagation()}
                        className="w-full bg-black/40 border border-white/20 rounded px-2 py-0.5 text-xs text-white outline-none focus:border-[#FCBC00]"
                      />
                    ) : (
                      <span className="truncate font-medium">{session.title || 'Untitled Session'}</span>
                    )}
                  </div>

                  <div className="flex items-center gap-1 shrink-0" onClick={(e) => e.stopPropagation()}>
                    {isEditing ? (
                      <>
                        <button
                          type="button"
                          onClick={() => void renameSession(session.id, editTitle)}
                          className="p-1 hover:text-emerald-400 text-[#998f8a] transition-colors"
                          title="Save"
                        >
                          <Check size={13} />
                        </button>
                        <button
                          type="button"
                          onClick={() => setEditingSessionId(null)}
                          className="p-1 hover:text-white text-[#998f8a] transition-colors"
                          title="Cancel"
                        >
                          <X size={13} />
                        </button>
                      </>
                    ) : (
                      <>
                        <button
                          type="button"
                          onClick={() => {
                            setEditingSessionId(session.id);
                            setEditTitle(session.title);
                          }}
                          className="p-1 rounded opacity-0 group-hover:opacity-100 hover:text-white text-[#998f8a] hover:bg-white/10 transition-all"
                          title="Rename"
                        >
                          <Edit2 size={12} />
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            if (isDeleting) {
                              void deleteSession(session.id);
                            } else {
                              setDeletingSessionId(session.id);
                              setTimeout(() => {
                                setDeletingSessionId((curr) => (curr === session.id ? null : curr));
                              }, 3000);
                            }
                          }}
                          className={`p-1 rounded transition-all ${
                            isDeleting
                              ? 'text-red-400 bg-red-500/10 opacity-100 font-semibold text-[10px] px-1.5'
                              : 'opacity-0 group-hover:opacity-100 hover:text-red-400 text-[#998f8a] hover:bg-white/10'
                          }`}
                          title={isDeleting ? 'Click again to confirm delete' : 'Delete chat'}
                        >
                          {isDeleting ? 'Delete?' : <Trash2 size={12} />}
                        </button>
                      </>
                    )}
                  </div>
                </div>
              );
            })
          )}
        </div>
      ) : (
        /* ── CHAT CONVERSATION STREAM ── */
        <>
          {activeSession && (
            <div className="flex items-center justify-between border-b border-[#242220] bg-[#141211] px-3.5 py-1.5 text-[11px] text-[#998f8a]">
              <div className="flex items-center gap-1.5 min-w-0">
                <MessageSquare size={12} className="text-[#FCBC00] shrink-0" />
                <span className="truncate font-medium text-stone-300">
                  {activeSession.title || 'Current Chat'}
                </span>
              </div>
              <button
                type="button"
                onClick={() => setShowHistory(true)}
                className="text-[10px] text-[#FCBC00] hover:underline cursor-pointer shrink-0 ml-2"
              >
                Switch
              </button>
            </div>
          )}

          <div ref={scrollRef} className="flex-1 overflow-y-auto custom-scrollbar p-3.5 space-y-3">
            {messages.length === 0 ? (
              <div className="flex flex-col items-center justify-center py-6 text-center">
                <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-white/10 bg-white/5 text-[#FCBC00] shadow-sm mb-3">
                  <Network size={22} />
                </div>
                <h4 className="text-sm font-semibold text-[#f5f0ed]">
                  Explore Your Visual Library
                </h4>
                <p className="mt-1 max-w-[280px] text-xs text-[#998f8a] leading-relaxed">
                  Search with natural language. Found photos, camera gear, places, and themes will automatically populate the media graph.
                </p>

                <div className="mt-4 flex flex-col gap-1.5 w-full">
                  <span className="text-[10px] font-semibold uppercase tracking-wider text-[#7e7672] text-left px-1">
                    Try Asking
                  </span>
                  {STARTER_PROMPTS.map((prompt, i) => (
                    <button
                      key={i}
                      type="button"
                      onClick={() => void handleSend(prompt.query)}
                      className="text-left rounded-xl border border-white/5 bg-[#1c1a18] px-3 py-2 text-xs text-stone-300 hover:border-white/15 hover:bg-[#23201d] hover:text-white transition-colors cursor-pointer"
                    >
                      {prompt.label}
                    </button>
                  ))}
                </div>
              </div>
            ) : (
              messages.map((m, idx) => (
                <div
                  key={idx}
                  className={`flex flex-col ${
                    m.role === 'user' ? 'items-end' : 'items-start'
                  }`}
                >
                  <div
                    className={`rounded-2xl px-3.5 py-2.5 text-xs leading-relaxed max-w-[88%] shadow-sm ${
                      m.role === 'user'
                        ? 'bg-white/15 text-white border border-white/10 rounded-tr-xs'
                        : 'bg-[#1e1c1a] text-stone-200 border border-white/5 rounded-tl-xs'
                    }`}
                  >
                    <p className="whitespace-pre-wrap break-words">{m.content}</p>
                    {typeof m.photoCount === 'number' && m.photoCount > 0 && (
                      <div className="mt-2 inline-flex items-center gap-1.5 rounded-md border border-[#FCBC00]/30 bg-[#FCBC00]/10 px-2 py-0.5 text-[10px] font-medium text-[#FCBC00]">
                        <Sparkles size={11} />
                        <span>
                          {m.photoCount} photo{m.photoCount === 1 ? '' : 's'} clustered on graph
                        </span>
                      </div>
                    )}
                  </div>
                </div>
              ))
            )}

            {sending && (
              <div className="flex items-center gap-2 rounded-2xl rounded-tl-xs border border-white/5 bg-[#1e1c1a] px-3.5 py-2 text-xs text-[#998f8a] max-w-[85%] shadow-sm">
                <Loader2 size={13} className="animate-spin text-[#FCBC00]" />
                <span>Searching library & clustering...</span>
              </div>
            )}
          </div>

          {/* Bottom Chat Input */}
          <div className="border-t border-[#242220] bg-[#161413]">
            <ChatInput
              value={input}
              onChange={setInput}
              onSend={(t) => void handleSend(t)}
              disabled={sending}
              placeholder="Ask Prism to find or cluster photos..."
            />
          </div>
        </>
      )}
    </aside>
  );
};
