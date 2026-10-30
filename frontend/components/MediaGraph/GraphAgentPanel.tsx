/**
 * GraphAgentPanel — media-graph M3, spec §4.4/§4.6.
 *
 * The right rail the graph view shares space with: a session list (drop-in
 * `<SessionSidebar/>`), a minimal conversation stream, and a ChatInput-
 * compatible send path that talks to `POST /agent/chat` directly. The M2
 * focus contract flows through here: a tolerant NDJSON parser folds
 * `progress`/`result` lines, and any `result` chunk carrying `clusters`
 * hydrates the media-graph store (§4.6 first bullet).
 *
 * Deliberate M4 boundary: NO edit to `AgentView.tsx`/`useAgentView.ts` (its
 * grid + store is untouched); the send call carries `active_cluster_id`
 * alongside `session_id` — the server ignores the extra field today, M4
 * wires the referent injection server-side.
 */
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { X, PanelRightClose, PanelRightOpen } from 'lucide-react';

import { SessionItem } from '../AgentView/types';
import { SessionSidebar } from '../AgentView/SessionSidebar';
import { ChatInput } from '../AgentView/ChatInput';
import { API_BASE } from '../../constants';
import { useMediaGraphStore } from '../../store/mediaGraphStore';
import { AgentResultChunk, Photo, WireGraphContext } from './types';
import { useFocusTrap } from '../../hooks/useFocusTrap';

interface PanelMessage {
  role: 'user' | 'assistant';
  content: string;
  /** Count only — full grids live in the agent view / graph canvas. */
  photoCount?: number;
}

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
 * GraphAgentPanel - Collapsible right rail.
 */
export const GraphAgentPanel: React.FC<GraphAgentPanelProps> = ({ open, onToggle }) => {
  const [sessions, setSessions] = useState<SessionItem[]>([]);
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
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

  useFocusTrap(open, railRef, onToggle);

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
  }, [messages]);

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

      try {
        const response = await fetch(`${API_BASE}/api/v1/agent/chat`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            message: query,
            // persisted only in-memory (D9); the server creates rows by uuid
            session_id: activeSessionId ?? undefined,
            // M4 referent injection hint — server ignores it for now.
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
            if (isResultChunk(data)) {
              assistantText += (data.text ?? '') + '\n';
              photoCount = Math.max(photoCount, (data.photos as Photo[] | undefined)?.length ?? 0);
              // §4.6 FIRST bullet ONLY — the store hydrates clusters.
              hydrateFromResult(data);
            } else if (isGraphContext(data)) {
              hydrateFromResult(data);
            }
          }
        }
        if (buffer.trim()) {
          const data = parseNdjsonChunk(buffer);
          if (isResultChunk(data)) {
            assistantText += (data.text ?? '') + '\n';
            photoCount = Math.max(photoCount, (data.photos as Photo[] | undefined)?.length ?? 0);
            hydrateFromResult(data);
          }
        }
        const trimmed = assistantText.trim();
        setMessages((prev) => [
          ...prev,
          { role: 'assistant', content: trimmed || 'No search response produced.', photoCount },
        ]);
        await refreshSessions();
      } catch {
        setMessages((prev) => [
          ...prev,
          { role: 'assistant', content: 'The assistant stream failed — try again.' },
        ]);
      } finally {
        setSending(false);
      }
    },
    [input, sending, activeSessionId, activeClusterId, hydrateFromResult, refreshSessions]
  );

  if (!open) {
    return (
      <button
        type="button"
        onClick={onToggle}
        className="absolute right-3 top-3 z-20 flex items-center gap-1.5 rounded-xl border border-white/10 bg-[#1f1c1a]/90 px-3 py-2 text-[11px] font-medium text-[#f5f0ed] hover:bg-[#2a2622] transition-colors cursor-pointer"
        aria-label="Open graph agent panel"
      >
        <PanelRightOpen size={14} />
        Agent
      </button>
    );
  }

  return (
    <aside
      ref={railRef}
      className="flex h-full w-[340px] shrink-0 flex-col border-l border-[#242220] bg-[#171615] select-none"
      aria-label="Graph agent panel"
    >
      {/* panel header: collapse beats close */}
      <div className="flex h-12 items-center justify-between gap-2 border-b border-[#242220] px-3">
        <span className="text-[11px] font-semibold uppercase tracking-widest text-[#998f8a]">
          Prism AI · graph
        </span>
        <button
          type="button"
          onClick={onToggle}
          className="p-1.5 rounded-lg text-[#998f8a] hover:text-white hover:bg-white/10 transition-colors cursor-pointer"
          aria-label="Collapse graph agent panel"
        >
          {busy ? <X size={15} /> : <PanelRightClose size={15} />}
        </button>
      </div>

      <SessionSidebar
        sessions={sessions}
        activeSessionId={activeSessionId}
        isOpen
        onToggle={onToggle}
        onSelectSession={(id) => void selectSession(id)}
        onCreateSession={() => void createSession()}
        onRenameSession={(id, title) => void renameSession(id, title)}
        onDeleteSession={(id) => void deleteSession(id)}
      />

      {/* Conversation stream — text-only; photos live on the canvas + cards. */}
      <div ref={scrollRef} className="flex-1 overflow-y-auto custom-scrollbar px-3 py-3 space-y-2">
        {messages.length === 0 && (
          <p className="py-6 text-center text-xs text-[#998f8a]">
            Ask something like “photos of the Eiffel Tower” — cluster cards will appear under the canvas.
          </p>
        )}
        {messages.map((m, idx) => (
          <div
            key={idx}
            className={`max-w-[92%] rounded-2xl px-3 py-2 text-xs leading-relaxed ${
              m.role === 'user'
                ? 'bg-white/90 text-black font-medium ml-auto rounded-tr-none'
                : 'bg-[#1d1b1a] text-gray-200 border border-white/10 rounded-tl-none'
            }`}
          >
            {m.content}
            {typeof m.photoCount === 'number' && m.photoCount > 0 && (
              <span className="mt-1 block text-[10px] text-[#998f8a]">
                {m.photoCount} photo{m.photoCount === 1 ? '' : 's'}
              </span>
            )}
          </div>
        ))}
      </div>

      <ChatInput value={input} onChange={setInput} onSend={(t) => void handleSend(t)} disabled={sending} />
    </aside>
  );
};
