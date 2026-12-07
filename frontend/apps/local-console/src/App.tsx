import React, { useEffect, useMemo, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { Toaster, toast } from 'sonner';
import {
  Activity,
  ArrowRight,
  BookMarked,
  Bot,
  Brain,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Copy,
  Cpu,
  Database,
  Download,
  FileCode2,
  FileText,
  FolderGit2,
  Inbox,
  Loader2,
  Moon,
  Pencil,
  Plug,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Share2,
  ShieldCheck,
  Sparkles,
  Sun,
  ThumbsDown,
  ThumbsUp,
  Trash2,
  Wrench,
  X,
} from 'lucide-react';
import { api, bootstrapToken, setStoredToken } from './api';

type Tab = 'tools' | 'inbox' | 'memories' | 'settings';
type SettingsSubTab = 'llm' | 'model' | 'share' | 'privacy';

interface Memory {
  id: string;
  pool: string;
  memoryType: string;
  title: string;
  problem: string;
  rootCause?: string;
  solution: string;
  antiPattern?: string;
  priority: string;
  trust: string;
  state: string;
  hitCount: number;
  positiveFeedback?: number;
  negativeFeedback?: number;
  version: number;
  scope: { repoId?: string; errorCodes: string[]; techStack: string[] };
}

interface InboxItem {
  uid: string;
  source: string;
  sessionId: string;
  operation: string;
  title: string;
  repoId: string;
  memoryType: string;
  problem: string;
  rootCause: string;
  solution: string;
  antiPattern: string;
  errorCodes: string[];
  editing?: boolean;
}

const TYPE_LABEL: Record<string, string> = {
  EXPERIENCE: '经验',
  TROUBLESHOOTING: '排障',
  CONSTRAINT: '规范',
  CONVENTION: '约定',
  PREFERENCE: '偏好',
  WORKFLOW: '流程',
};

const TRUST_LABEL: Record<string, string> = {
  VERIFIED: '已验证',
  OBSERVED: '实测',
  UNVERIFIED: '待确认',
};

const TOOL_BRAND: Record<string, { abbr: string; bg: string; fg: string }> = {
  opencode: { abbr: 'OC', bg: 'rgba(16,185,129,0.16)', fg: '#34d399' },
  codex: { abbr: 'CX', bg: 'rgba(59,130,246,0.16)', fg: '#60a5fa' },
  claude: { abbr: 'CC', bg: 'rgba(245,158,11,0.16)', fg: '#fbbf24' },
  codeagent: { abbr: 'CA', bg: 'rgba(139,92,246,0.18)', fg: '#a78bfa' },
  gemini: { abbr: 'GM', bg: 'rgba(14,165,233,0.16)', fg: '#38bdf8' },
  cursor: { abbr: 'CR', bg: 'rgba(236,72,153,0.16)', fg: '#f472b6' },
};

/** 轻量行内 Markdown 渲染：把 `code` 和 **bold** 渲染成精致样式，告别裸露星号/反引号 */
function RichText({ text }: { text: string }) {
  if (!text) return null;
  const parts = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return (
    <>
      {parts.map((part, i) => {
        if (part.startsWith('`') && part.endsWith('`') && part.length > 2) {
          return (
            <code key={i} className="inline-code">
              {part.slice(1, -1)}
            </code>
          );
        }
        if (part.startsWith('**') && part.endsWith('**') && part.length > 4) {
          return <strong key={i}>{part.slice(2, -2)}</strong>;
        }
        return <React.Fragment key={i}>{part}</React.Fragment>;
      })}
    </>
  );
}

export default function App() {
  const [token, setToken] = useState(bootstrapToken());
  const [tokenInput, setTokenInput] = useState(token);
  const [theme, setTheme] = useState<'dark' | 'light'>(() => {
    const saved = localStorage.getItem('memoria_theme');
    return saved === 'light' ? 'light' : 'dark';
  });
  const [tab, setTab] = useState<Tab>('memories');
  const [settingsSub, setSettingsSub] = useState<SettingsSubTab>('llm');
  const [error, setError] = useState<string | null>(null);

  const [dashboard, setDashboard] = useState<any>(null);
  const [memories, setMemories] = useState<Memory[]>([]);

  // 1. 工具接入与动态
  const [toolsData, setToolsData] = useState<{ proxyUrl: string; tools: any[] } | null>(null);
  const [activity, setActivity] = useState<{ recentMemories: any[]; recentSessions: any[] } | null>(null);
  const [connectingId, setConnectingId] = useState<string | null>(null);

  // 2. 待审收件箱（Triage 双栏）
  const [scanSource, setScanSource] = useState('all');
  const [scanning, setScanning] = useState(false);
  const [inbox, setInbox] = useState<InboxItem[]>([]);
  const [selectedInboxUid, setSelectedInboxUid] = useState<string | null>(null);
  const [scanMeta, setScanMeta] = useState<{ scanned: number; found: number } | null>(null);
  const [showPasteBox, setShowPasteBox] = useState(false);
  const [retroName, setRetroName] = useState('');
  const [retroRepo, setRetroRepo] = useState('');
  const [retroContent, setRetroContent] = useState('');

  // 3. 记忆库 + 右侧滑出式大抽屉
  const [filterQ, setFilterQ] = useState('');
  const [selectedRepo, setSelectedRepo] = useState<string>('ALL');
  const [selectedType, setSelectedType] = useState<string>('ALL');
  const [showCreateForm, setShowCreateForm] = useState(false);
  const [title, setTitle] = useState('');
  const [repoId, setRepoId] = useState('');
  const [memoryType, setMemoryType] = useState('EXPERIENCE');
  const [problem, setProblem] = useState('');
  const [solution, setSolution] = useState('');
  const [errorCodes, setErrorCodes] = useState('');
  const [techStack, setTechStack] = useState('');

  const [drawerMemId, setDrawerMemId] = useState<string | null>(null);
  const [drawerData, setDrawerData] = useState<any>(null);
  const [drawerEditMode, setDrawerEditMode] = useState(false);
  const [editTitle, setEditTitle] = useState('');
  const [editProblem, setEditProblem] = useState('');
  const [editRootCause, setEditRootCause] = useState('');
  const [editSolution, setEditSolution] = useState('');
  const [editAnti, setEditAnti] = useState('');
  const [evType, setEvType] = useState('CI');
  const [evSourceId, setEvSourceId] = useState('');
  const [evSummary, setEvSummary] = useState('');
  const [exportPreview, setExportPreview] = useState<{ title: string; filename: string; markdown: string } | null>(null);

  // 4. 设置
  const [llmEnabled, setLlmEnabled] = useState(false);
  const [llmBaseUrl, setLlmBaseUrl] = useState('http://127.0.0.1:11434/v1');
  const [llmModel, setLlmModel] = useState('qwen2.5-coder:7b');
  const [llmApiKey, setLlmApiKey] = useState('');
  const [llmHasKey, setLlmHasKey] = useState(false);

  const [embStatus, setEmbStatus] = useState<any>(null);
  const [embProvider, setEmbProvider] = useState('builtin');
  const [embEnabled, setEmbEnabled] = useState(true);
  const [embBaseUrl, setEmbBaseUrl] = useState('http://127.0.0.1:11434/v1');
  const [embModel, setEmbModel] = useState('bge-m3');
  const [embModelDir, setEmbModelDir] = useState('./models/bge-small-zh-v1.5');
  const [embDim, setEmbDim] = useState(256);
  const [embIdle, setEmbIdle] = useState(600);
  const [embTestResult, setEmbTestResult] = useState<any>(null);

  const [promId, setPromId] = useState('');
  const [promTarget, setPromTarget] = useState<'L2-Repo' | 'L2-Team'>('L2-Repo');
  const [promPreview, setPromPreview] = useState<any>(null);
  const [promotions, setPromotions] = useState<any[]>([]);

  const [showDiag, setShowDiag] = useState(false);
  const [diagQuery, setDiagQuery] = useState('');
  const [diagRepo, setDiagRepo] = useState('');
  const [diagResult, setDiagResult] = useState<any>(null);

  useEffect(() => {
    document.documentElement.setAttribute('data-theme', theme);
    localStorage.setItem('memoria_theme', theme);
  }, [theme]);

  const loadMemories = async (qOverride?: string) => {
    try {
      setError(null);
      const q = qOverride !== undefined ? qOverride : filterQ;
      const qs = new URLSearchParams();
      if (q.trim()) qs.set('q', q.trim());
      const [list, dash] = await Promise.all([
        api<Memory[]>(`/memories?${qs.toString()}`),
        api<any>('/dashboard').catch(() => null),
      ]);
      setMemories(list);
      if (dash) setDashboard(dash);
    } catch (e: any) {
      setError(e.message);
    }
  };

  const loadToolsAndActivity = async () => {
    try {
      setError(null);
      const [t, act] = await Promise.all([api<any>('/tools/status'), api<any>('/activity')]);
      setToolsData(t);
      setActivity(act);
    } catch (e: any) {
      setError(e.message);
    }
  };

  const loadLlmConfig = async () => {
    try {
      const cfg = await api<any>('/llm/config');
      setLlmEnabled(!!cfg.enabled);
      if (cfg.baseUrl) setLlmBaseUrl(cfg.baseUrl);
      if (cfg.model) setLlmModel(cfg.model);
      setLlmHasKey(!!cfg.hasApiKey);
    } catch {
      /* ignore */
    }
  };

  const loadEmbedding = async () => {
    try {
      const st = await api<any>('/embedding/status');
      setEmbStatus(st);
      const cfg = st?.worker?.config;
      if (cfg) {
        setEmbProvider(cfg.provider || 'builtin');
        setEmbEnabled(cfg.enabled !== false);
        setEmbBaseUrl(cfg.baseUrl || 'http://127.0.0.1:11434/v1');
        setEmbModel(cfg.model || 'bge-m3');
        setEmbModelDir(cfg.modelDir || './models/bge-small-zh-v1.5');
        setEmbDim(cfg.dimension || 256);
        setEmbIdle(cfg.idleUnloadSecs || 600);
      }
    } catch (e: any) {
      setError(e.message);
    }
  };

  const loadPromotions = async () => {
    try {
      setPromotions(await api('/promotions'));
    } catch (e: any) {
      setError(e.message);
    }
  };

  useEffect(() => {
    if (!token) return;
    loadMemories();
    loadToolsAndActivity();
  }, [token]);

  useEffect(() => {
    if (!token) return;
    if (tab === 'tools') loadToolsAndActivity();
    if (tab === 'settings' && settingsSub === 'llm') loadLlmConfig();
    if (tab === 'settings' && settingsSub === 'model') loadEmbedding();
    if (tab === 'settings' && settingsSub === 'share') loadPromotions();
  }, [tab, settingsSub, token]);

  const repoGroups = useMemo(() => {
    const map = new Map<string, number>();
    let personalCount = 0;
    for (const m of memories) {
      if (m.scope?.repoId) {
        map.set(m.scope.repoId, (map.get(m.scope.repoId) || 0) + 1);
      } else {
        personalCount++;
      }
    }
    return {
      personalCount,
      repos: Array.from(map.entries()).sort((a, b) => b[1] - a[1]),
    };
  }, [memories]);

  const visibleMemories = useMemo(() => {
    return memories.filter((m) => {
      if (selectedRepo === 'PERSONAL' && m.scope?.repoId) return false;
      if (selectedRepo !== 'ALL' && selectedRepo !== 'PERSONAL' && m.scope?.repoId !== selectedRepo) return false;
      if (selectedType !== 'ALL' && m.memoryType !== selectedType) return false;
      return true;
    });
  }, [memories, selectedRepo, selectedType]);

  const connectedCount = useMemo(
    () => (toolsData?.tools || []).filter((t) => t.connected).length,
    [toolsData]
  );

  const activeInboxItem = useMemo(
    () => inbox.find((x) => x.uid === selectedInboxUid) || inbox[0] || null,
    [inbox, selectedInboxUid]
  );

  const handleSaveToken = () => {
    setStoredToken(tokenInput);
    setToken(tokenInput.trim());
    toast.success('已连接到本地知微 Daemon');
  };

  const handleConnectTool = async (toolId: string, toolName: string) => {
    try {
      setConnectingId(toolId);
      const res = await api<any>('/tools/connect', {
        method: 'POST',
        body: JSON.stringify({ toolId }),
      });
      toast.success(`${toolName} 接入成功`, { description: `${res.message}（重启该工具生效）` });
      await loadToolsAndActivity();
    } catch (e: any) {
      toast.error(`接入失败：${e.message}`);
    } finally {
      setConnectingId(null);
    }
  };

  const scanIntoInbox = async () => {
    try {
      setScanning(true);
      const res = await api<any>('/sessions/scan-local', {
        method: 'POST',
        body: JSON.stringify({ source: scanSource, commit: false }),
      });
      setScanMeta({ scanned: res.scannedFiles || 0, found: res.proposalCount || 0 });
      const items: InboxItem[] = (res.proposals || [])
        .filter((x: any) => x.proposal?.operation !== 'NOOP')
        .map((x: any, idx: number) => {
          const d = x.proposal?.draft || {};
          return {
            uid: `${x.sessionId}-${idx}-${Date.now()}`,
            source: x.source || '本机历史',
            sessionId: x.sessionId || '',
            operation: x.proposal?.operation || 'ADD',
            title: d.title || '未命名经验',
            repoId: d.repoId || '',
            memoryType: d.memoryType || 'EXPERIENCE',
            problem: d.problem || '',
            rootCause: d.rootCause || '',
            solution: d.solution || '',
            antiPattern: d.antiPattern || '',
            errorCodes: d.errorCodes || [],
          };
        });
      setInbox(items);
      setSelectedInboxUid(items[0]?.uid || null);
      if (items.length === 0) {
        toast.info(`已检查 ${res.scannedFiles} 个会话`, { description: '所有高价值经验都已经在记忆库中了。' });
      } else {
        toast.success(`发现 ${items.length} 条待审新经验`);
      }
    } catch (e: any) {
      toast.error(e.message);
    } finally {
      setScanning(false);
    }
  };

  const extractPasteToInbox = async () => {
    if (!retroContent.trim()) return;
    try {
      const res = await api<any>('/sessions/import', {
        method: 'POST',
        body: JSON.stringify({
          content: retroContent,
          sessionName: retroName || undefined,
          repoId: retroRepo || undefined,
          commit: false,
        }),
      });
      const items: InboxItem[] = (res.proposals || []).map((p: any, idx: number) => {
        const d = p.draft || {};
        return {
          uid: `paste-${idx}-${Date.now()}`,
          source: '手动粘贴',
          sessionId: res.sessionId || 'paste',
          operation: p.operation || 'ADD',
          title: d.title || retroName || '粘贴提炼经验',
          repoId: d.repoId || retroRepo || '',
          memoryType: d.memoryType || 'EXPERIENCE',
          problem: d.problem || '',
          rootCause: d.rootCause || '',
          solution: d.solution || '',
          antiPattern: d.antiPattern || '',
          errorCodes: d.errorCodes || [],
        };
      });
      if (items.length === 0) {
        toast.warning('未识别出明确的工程问题与解法');
      } else {
        setInbox((prev) => [...items, ...prev]);
        setSelectedInboxUid(items[0].uid);
        setRetroContent('');
        setShowPasteBox(false);
        toast.success(`已提炼 ${items.length} 条候选放入收件箱`);
      }
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const acceptInboxItem = async (item: InboxItem) => {
    try {
      await api('/memories', {
        method: 'POST',
        body: JSON.stringify({
          pool: item.repoId.trim() ? 'L1-Repo' : 'L1-Personal',
          memoryType: item.memoryType,
          title: item.title,
          repoId: item.repoId.trim() || null,
          problem: item.problem,
          rootCause: item.rootCause || null,
          solution: item.solution,
          antiPattern: item.antiPattern || null,
          errorCodes: item.errorCodes,
          tags: ['inbox-approved', item.source.toLowerCase()],
        }),
      });
      setInbox((prev) => {
        const next = prev.filter((x) => x.uid !== item.uid);
        if (selectedInboxUid === item.uid) setSelectedInboxUid(next[0]?.uid || null);
        return next;
      });
      toast.success('已收入记忆库', { description: item.title });
      await loadMemories();
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const ignoreInboxItem = (uid: string) => {
    setInbox((prev) => {
      const next = prev.filter((x) => x.uid !== uid);
      if (selectedInboxUid === uid) setSelectedInboxUid(next[0]?.uid || null);
      return next;
    });
    toast.info('已忽略该候选');
  };

  const updateInboxItem = (uid: string, patch: Partial<InboxItem>) => {
    setInbox((prev) => prev.map((x) => (x.uid === uid ? { ...x, ...patch } : x)));
  };

  const openDrawer = async (id: string, editImmediately = false) => {
    try {
      setDrawerMemId(id);
      setDrawerEditMode(editImmediately);
      const d = await api<any>(`/memories/${id}`);
      setDrawerData(d);
      setEditTitle(d.memory.title || '');
      setEditProblem(d.memory.problem || '');
      setEditRootCause(d.memory.rootCause || '');
      setEditSolution(d.memory.solution || '');
      setEditAnti(d.memory.antiPattern || '');
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const closeDrawer = () => {
    setDrawerMemId(null);
    setDrawerData(null);
    setDrawerEditMode(false);
  };

  const saveEdit = async (id: string) => {
    try {
      await api(`/memories/${id}`, {
        method: 'PATCH',
        body: JSON.stringify({
          title: editTitle,
          problem: editProblem,
          rootCause: editRootCause,
          solution: editSolution,
          antiPattern: editAnti,
        }),
      });
      toast.success('修改已保存', { description: '版本号已递增并重建向量索引' });
      setDrawerData(await api<any>(`/memories/${id}`));
      setDrawerEditMode(false);
      await loadMemories();
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const submitEvidence = async (id: string) => {
    if (!evSourceId.trim()) return;
    try {
      await api(`/memories/${id}/evidence`, {
        method: 'POST',
        body: JSON.stringify({ sourceType: evType, sourceId: evSourceId.trim(), summary: evSummary.trim() || undefined }),
      });
      setEvSourceId('');
      setEvSummary('');
      toast.success('已补充验证证据');
      setDrawerData(await api<any>(`/memories/${id}`));
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const handleCreate = async () => {
    if (!title.trim() && !problem.trim()) {
      toast.warning('请至少填写标题或问题描述');
      return;
    }
    try {
      await api('/memories', {
        method: 'POST',
        body: JSON.stringify({
          pool: repoId.trim() ? 'L1-Repo' : 'L1-Personal',
          memoryType,
          title: title.trim() || problem.trim().slice(0, 40),
          repoId: repoId.trim() || null,
          problem,
          solution,
          errorCodes: splitCsv(errorCodes),
          techStack: splitCsv(techStack),
        }),
      });
      setTitle('');
      setProblem('');
      setSolution('');
      setErrorCodes('');
      setTechStack('');
      setShowCreateForm(false);
      toast.success('已存入记忆库');
      await loadMemories();
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const handleDelete = async (id: string) => {
    await api(`/memories/${id}`, { method: 'DELETE' });
    if (drawerMemId === id) closeDrawer();
    toast.success('已删除该条记忆');
    await loadMemories();
  };

  const handleFeedback = async (id: string, positive: boolean, e?: React.MouseEvent) => {
    e?.stopPropagation();
    const res = await api<any>(`/memories/${id}/feedback`, {
      method: 'POST',
      body: JSON.stringify({ positive }),
    });
    toast.success(res.autoQuarantined ? '连续负反馈触发熔断，已暂停注入' : positive ? '已标记有用' : '已降低召回权重');
    await loadMemories();
    if (drawerMemId === id) setDrawerData(await api<any>(`/memories/${id}`));
  };

  const generateSkill = async (id: string, e?: React.MouseEvent) => {
    e?.stopPropagation();
    try {
      const res = await api<any>(`/memories/${id}/synthesize-skill`, { method: 'POST' });
      setExportPreview({ title: `可执行 Skill · ${res.slug}`, filename: 'SKILL.md', markdown: res.markdown });
    } catch (err: any) {
      toast.error(err.message);
    }
  };

  const exportAgentsMd = async () => {
    try {
      const res = await api<any>('/export/agents-md', {
        method: 'POST',
        body: JSON.stringify({ repoId: selectedRepo === 'ALL' ? null : selectedRepo }),
      });
      setExportPreview({
        title: `AGENTS.md（含 ${res.count} 条有效记忆，可直接放进项目根目录）`,
        filename: 'AGENTS.md',
        markdown: res.markdown,
      });
    } catch (err: any) {
      toast.error(err.message);
    }
  };

  const saveLlmConfig = async () => {
    try {
      await api('/llm/config', {
        method: 'POST',
        body: JSON.stringify({ enabled: llmEnabled, baseUrl: llmBaseUrl.trim(), model: llmModel.trim(), apiKey: llmApiKey.trim() }),
      });
      setLlmApiKey('');
      toast.success('精炼大模型配置已保存');
      await loadLlmConfig();
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const saveEmbeddingConfig = async () => {
    try {
      await api('/embedding/config', {
        method: 'POST',
        body: JSON.stringify({
          provider: embProvider,
          enabled: embEnabled,
          baseUrl: embProvider === 'local-http' ? embBaseUrl : undefined,
          model: embProvider === 'builtin' ? undefined : embModel,
          modelDir: embProvider === 'onnx' ? embModelDir : undefined,
          dimension: embDim,
          idleUnloadSecs: embIdle,
        }),
      });
      toast.success('语义搜索配置已热生效');
      await loadEmbedding();
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const runDiagSearch = async () => {
    if (!diagQuery.trim()) return;
    try {
      setDiagResult(
        await api('/search/explain', {
          method: 'POST',
          body: JSON.stringify({ query: diagQuery.trim(), repoId: diagRepo.trim() || undefined }),
        })
      );
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const navItems: { id: Tab; label: string; icon: React.ReactNode; count?: number; highlight?: boolean }[] = [
    { id: 'memories', label: '我的记忆库', icon: <BookMarked size={16} />, count: memories.length },
    { id: 'inbox', label: '待审收件箱', icon: <Inbox size={16} />, count: inbox.length || undefined, highlight: inbox.length > 0 },
    { id: 'tools', label: '工具与动态', icon: <Plug size={16} />, count: connectedCount || undefined },
    { id: 'settings', label: '系统设置', icon: <Settings size={16} /> },
  ];

  return (
    <>
      <Toaster position="bottom-right" theme={theme} richColors closeButton />

      <div className="app-shell">
        {/* 左侧精简导航栏 */}
        <aside className="sidebar">
          <div className="brand">
            <div className="brand-mark"><Brain size={18} /></div>
            <div>
              <h1>知微 · Memoria</h1>
              <p>AI 编程记忆工作台</p>
            </div>
          </div>

          <div className="nav-group-label">工作台</div>
          <nav style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
            {navItems.map((item) => {
              const active = tab === item.id;
              return (
                <button key={item.id} className={`nav-item ${active ? 'active' : ''}`} onClick={() => setTab(item.id)}>
                  {active && (
                    <motion.div
                      layoutId="nav-active-bg"
                      className="nav-active-bg"
                      transition={{ type: 'spring', stiffness: 420, damping: 32 }}
                    />
                  )}
                  <span className="nav-left">{item.icon}<span>{item.label}</span></span>
                  {item.count !== undefined && (
                    <span className={`nav-count ${item.highlight ? 'highlight' : ''}`}>{item.count}</span>
                  )}
                </button>
              );
            })}
          </nav>

          <div className="sidebar-status">
            <div className="row spread">
              <span className="row" style={{ gap: 7, fontWeight: 600 }}>
                <span className="live-dot" /> Daemon 在线
              </span>
              <span className="muted" style={{ fontSize: 11 }}>
                {dashboard ? `${(dashboard.stats.dbSizeBytes / 1024).toFixed(0)} KB` : ''}
              </span>
            </div>
            <div className="muted" style={{ fontSize: 11.5, lineHeight: 1.5 }}>
              已接入 <b>{connectedCount}</b> 款工具 · 覆盖 <b>{repoGroups.repos.length}</b> 个项目
            </div>
          </div>
        </aside>

        {/* 右侧主工作区 */}
        <div className="workspace">
          {/* 顶部 Command Bar */}
          <header className="topbar">
            <div className="cmd-search">
              <Search size={15} />
              <input
                value={filterQ}
                onChange={(e) => setFilterQ(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    setTab('memories');
                    loadMemories();
                  }
                }}
                placeholder="全局搜索记忆、报错码或项目名（回车检索）..."
              />
            </div>

            <div className="row">
              <button
                className="btn btn-primary btn-sm"
                disabled={scanning}
                onClick={() => {
                  setTab('inbox');
                  scanIntoInbox();
                }}
              >
                {scanning ? <Loader2 size={13} className="spin" /> : <Sparkles size={13} />}
                扫描本机历史
              </button>
              <button
                className="btn btn-secondary btn-icon"
                title={theme === 'dark' ? '切换瓷白浅色主题' : '切换极光深色主题'}
                onClick={() => setTheme((t) => (t === 'dark' ? 'light' : 'dark'))}
              >
                {theme === 'dark' ? <Sun size={15} /> : <Moon size={15} />}
              </button>
            </div>
          </header>

          <main className="content">
            {!token && (
              <div className="banner">
                请输入本地访问 Token（运行 <code>memoria console</code> 会自动填入）：
                <div className="row" style={{ marginTop: 8 }}>
                  <input value={tokenInput} onChange={(e) => setTokenInput(e.target.value)} placeholder="Bearer Token" style={{ maxWidth: 320 }} />
                  <button className="btn btn-primary btn-sm" onClick={handleSaveToken}>连接</button>
                </div>
              </div>
            )}
            {error && <div className="banner">{error}</div>}

            {/* ==================== 1. 我的记忆库（2 列 Bento 卡片 + 右侧滑出抽屉） ==================== */}
            {tab === 'memories' && (
              <section key="memories" className="page-enter">
                <div className="row spread" style={{ marginBottom: 16 }}>
                  <div>
                    <h2 style={{ margin: 0, fontSize: 21, fontWeight: 700, letterSpacing: '-0.02em' }}>我的记忆库</h2>
                    <div className="muted" style={{ marginTop: 4 }}>
                      点击任意卡片在右侧展开完整根因、编辑与证据；一键导出项目 <code>AGENTS.md</code> 或可执行 <code>SKILL.md</code>
                    </div>
                  </div>
                  <div className="row">
                    <button className="btn btn-secondary" onClick={exportAgentsMd}>
                      <FileText size={14} /> 导出 AGENTS.md
                    </button>
                    <button className="btn btn-primary" onClick={() => setShowCreateForm((v) => !v)}>
                      <Plus size={14} /> {showCreateForm ? '收起' : '手动记一条'}
                    </button>
                  </div>
                </div>

                {/* 项目与类型筛选条 */}
                <div className="row spread" style={{ marginBottom: 16, gap: 10 }}>
                  <div className="row" style={{ gap: 6 }}>
                    <button className={`chip ${selectedRepo === 'ALL' ? 'active' : ''}`} onClick={() => setSelectedRepo('ALL')}>
                      全部 ({memories.length})
                    </button>
                    {repoGroups.personalCount > 0 && (
                      <button className={`chip ${selectedRepo === 'PERSONAL' ? 'active' : ''}`} onClick={() => setSelectedRepo('PERSONAL')}>
                        个人通用 ({repoGroups.personalCount})
                      </button>
                    )}
                    {repoGroups.repos.map(([repo, count]) => (
                      <button key={repo} className={`chip ${selectedRepo === repo ? 'active' : ''}`} onClick={() => setSelectedRepo(repo)}>
                        <FolderGit2 size={12} /> {repo} ({count})
                      </button>
                    ))}
                  </div>
                  <select value={selectedType} onChange={(e) => setSelectedType(e.target.value)} style={{ width: 126 }}>
                    <option value="ALL">全部类型</option>
                    <option value="TROUBLESHOOTING">排障</option>
                    <option value="EXPERIENCE">经验</option>
                    <option value="CONSTRAINT">规范</option>
                    <option value="PREFERENCE">偏好</option>
                  </select>
                </div>

                <AnimatePresence>
                  {showCreateForm && (
                    <motion.div
                      initial={{ opacity: 0, height: 0 }}
                      animate={{ opacity: 1, height: 'auto' }}
                      exit={{ opacity: 0, height: 0 }}
                      style={{ overflow: 'hidden', marginBottom: 16 }}
                    >
                      <div className="card form-box" style={{ borderColor: 'var(--accent)' }}>
                        <strong>手动记录一条工程经验</strong>
                        <div className="form-grid">
                          <input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="一句话标题" />
                          <input value={repoId} onChange={(e) => setRepoId(e.target.value)} placeholder="所属项目（留空表示通用）" />
                          <select value={memoryType} onChange={(e) => setMemoryType(e.target.value)}>
                            <option value="EXPERIENCE">经验总结</option>
                            <option value="TROUBLESHOOTING">排障避坑</option>
                            <option value="CONSTRAINT">强制规范</option>
                            <option value="CONVENTION">团队约定</option>
                            <option value="PREFERENCE">个人偏好</option>
                          </select>
                          <input value={errorCodes} onChange={(e) => setErrorCodes(e.target.value)} placeholder="报错码（可选，逗号分隔）" />
                        </div>
                        <textarea value={problem} onChange={(e) => setProblem(e.target.value)} placeholder="场景 / 遇到的问题" />
                        <textarea value={solution} onChange={(e) => setSolution(e.target.value)} placeholder="最终解法 / 规范结论" />
                        <div className="row">
                          <button className="btn btn-primary btn-sm" onClick={handleCreate}>保存</button>
                          <button className="btn btn-secondary btn-sm" onClick={() => setShowCreateForm(false)}>取消</button>
                        </div>
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>

                {visibleMemories.length === 0 ? (
                  <div className="card empty-state">
                    <div className="empty-icon"><BookMarked size={24} /></div>
                    <strong>当前筛选下暂无记忆</strong>
                    <div className="muted">试试切换项目筛选，或点右上角「扫描本机历史」从 OpenCode / Codex 中挖掘经验。</div>
                  </div>
                ) : (
                  <div className="bento-memories">
                    {visibleMemories.map((m) => (
                      <div
                        key={m.id}
                        className={`card card-hover mem-card ${drawerMemId === m.id ? 'card-selected' : ''}`}
                        onClick={() => openDrawer(m.id, false)}
                      >
                        <div style={{ display: 'grid', gap: 9 }}>
                          <div className="row spread">
                            <div className="row" style={{ gap: 6 }}>
                              <span className={`pill ${m.scope?.repoId ? 'p-repo' : 'p-personal'}`}>
                                {m.scope?.repoId ? <><FolderGit2 size={11} /> {m.scope.repoId}</> : '个人通用'}
                              </span>
                              <span className={`pill ${m.memoryType === 'TROUBLESHOOTING' ? 'p-orange' : 'p-green'}`}>
                                {TYPE_LABEL[m.memoryType] || m.memoryType}
                              </span>
                              {m.state === 'QUARANTINED' && <span className="pill p-red">已暂停</span>}
                            </div>
                            <span className="muted" style={{ fontSize: 11.5 }}>v{m.version}</span>
                          </div>

                          <div className="mem-card-title">{m.title}</div>

                          <div className="mem-card-excerpt">
                            <RichText text={m.solution || m.rootCause || m.problem} />
                          </div>
                        </div>

                        <div className="mem-card-footer">
                          <div className="row" style={{ gap: 6 }}>
                            <button className="btn btn-ghost btn-sm" onClick={(e) => handleFeedback(m.id, true, e)}>
                              <ThumbsUp size={12} /> {m.positiveFeedback || 0}
                            </button>
                            <button className="btn btn-ghost btn-sm" onClick={(e) => handleFeedback(m.id, false, e)}>
                              <ThumbsDown size={12} /> {m.negativeFeedback || 0}
                            </button>
                            <button className="btn btn-ghost btn-sm" onClick={(e) => generateSkill(m.id, e)}>
                              <FileCode2 size={12} /> Skill
                            </button>
                          </div>
                          <span className="row" style={{ gap: 4, color: 'var(--accent)', fontWeight: 500, fontSize: 12 }}>
                            查看详情 <ArrowRight size={12} />
                          </span>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </section>
            )}

            {/* ==================== 2. 待审收件箱（Linear Triage 双栏审阅） ==================== */}
            {tab === 'inbox' && (
              <section key="inbox" className="page-enter">
                <div className="row spread" style={{ marginBottom: 16 }}>
                  <div>
                    <h2 style={{ margin: 0, fontSize: 21, fontWeight: 700, letterSpacing: '-0.02em' }}>待审收件箱</h2>
                    <div className="muted" style={{ marginTop: 4 }}>
                      从历史会话提炼的候选经验先在这里把关，有用的收录、废话直接忽略。
                    </div>
                  </div>
                  <div className="row">
                    <select value={scanSource} onChange={(e) => setScanSource(e.target.value)} style={{ width: 230 }}>
                      <option value="all">扫描全部本机工具</option>
                      <option value="opencode">仅 OpenCode</option>
                      <option value="codex">仅 Codex CLI</option>
                      <option value="claude">仅 Claude Code</option>
                      <option value="codeagent">仅 CodeAgentCLI</option>
                      <option value="antigravity">仅 Antigravity</option>
                    </select>
                    <button className="btn btn-primary" disabled={scanning} onClick={scanIntoInbox}>
                      {scanning ? <Loader2 size={14} className="spin" /> : <Sparkles size={14} />}
                      {scanning ? '扫描中...' : '扫描到收件箱'}
                    </button>
                    <button className="btn btn-secondary" onClick={() => setShowPasteBox((v) => !v)}>
                      <Plus size={14} /> 粘贴对话
                    </button>
                  </div>
                </div>

                {showPasteBox && (
                  <div className="card form-box" style={{ marginBottom: 16, borderColor: 'var(--accent)' }}>
                    <strong>手动粘贴一段对话或排障日志</strong>
                    <div className="form-grid">
                      <input value={retroName} onChange={(e) => setRetroName(e.target.value)} placeholder="标题（可选）" />
                      <input value={retroRepo} onChange={(e) => setRetroRepo(e.target.value)} placeholder="所属项目（可选）" />
                    </div>
                    <textarea value={retroContent} onChange={(e) => setRetroContent(e.target.value)} placeholder="粘贴任意聊天记录或排障过程..." style={{ minHeight: 110 }} />
                    <div>
                      <button className="btn btn-primary btn-sm" onClick={extractPasteToInbox}>提炼到收件箱</button>
                    </div>
                  </div>
                )}

                {inbox.length === 0 ? (
                  <div className="card empty-state">
                    <div className="empty-icon"><Inbox size={26} /></div>
                    <strong style={{ fontSize: 16 }}>收件箱已清空</strong>
                    <div className="muted" style={{ maxWidth: 420 }}>
                      {scanMeta
                        ? `上次检查了 ${scanMeta.scanned} 个会话，所有高价值经验均已处理完毕。`
                        : '点击下方按钮扫描你电脑上的 OpenCode / Codex / Claude / CodeAgentCLI 历史，挑选高价值经验入库。'}
                    </div>
                    <button className="btn btn-primary" style={{ marginTop: 6 }} disabled={scanning} onClick={scanIntoInbox}>
                      {scanning ? <Loader2 size={14} className="spin" /> : <Sparkles size={14} />}
                      立即扫描本机历史
                    </button>
                  </div>
                ) : (
                  <div className="triage-grid">
                    {/* 左侧待审队列 */}
                    <div className="triage-list">
                      {inbox.map((item) => (
                        <button
                          key={item.uid}
                          className={`triage-item ${activeInboxItem?.uid === item.uid ? 'active' : ''}`}
                          onClick={() => setSelectedInboxUid(item.uid)}
                        >
                          <div className="row" style={{ gap: 5, marginBottom: 5 }}>
                            <span className="pill p-repo">{item.source}</span>
                            {item.repoId && <span className="pill p-personal">{item.repoId}</span>}
                          </div>
                          <div style={{ fontSize: 13.5, fontWeight: 600, lineHeight: 1.4 }}>{item.title}</div>
                        </button>
                      ))}
                    </div>

                    {/* 右侧聚焦审阅大卡片 */}
                    {activeInboxItem && (
                      <div className="card" style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
                        <div className="row spread" style={{ alignItems: 'flex-start' }}>
                          <div>
                            <div className="row" style={{ gap: 6, marginBottom: 8 }}>
                              <span className="pill p-repo">{activeInboxItem.source}</span>
                              <span className="pill p-personal">{activeInboxItem.repoId || '个人通用'}</span>
                              <span className="pill p-green">{TYPE_LABEL[activeInboxItem.memoryType] || activeInboxItem.memoryType}</span>
                            </div>
                            <h3 style={{ margin: 0, fontSize: 17 }}>{activeInboxItem.title}</h3>
                          </div>
                          <div className="row">
                            <button className="btn btn-primary" onClick={() => acceptInboxItem(activeInboxItem)}>
                              <Check size={14} /> 收入记忆库
                            </button>
                            <button className="btn btn-secondary" onClick={() => updateInboxItem(activeInboxItem.uid, { editing: !activeInboxItem.editing })}>
                              <Pencil size={14} /> {activeInboxItem.editing ? '预览' : '微调'}
                            </button>
                            <button className="btn btn-danger" onClick={() => ignoreInboxItem(activeInboxItem.uid)}>
                              <X size={14} /> 忽略
                            </button>
                          </div>
                        </div>

                        {!activeInboxItem.editing ? (
                          <div style={{ display: 'grid', gap: 10 }}>
                            {activeInboxItem.problem && (
                              <div className="detail-block b-problem">
                                <span className="detail-block-label">场景 / 问题</span>
                                <RichText text={activeInboxItem.problem} />
                              </div>
                            )}
                            {activeInboxItem.rootCause && (
                              <div className="detail-block b-root">
                                <span className="detail-block-label">根因分析</span>
                                <RichText text={activeInboxItem.rootCause} />
                              </div>
                            )}
                            {activeInboxItem.solution && (
                              <div className="detail-block b-solution">
                                <span className="detail-block-label">结论 / 解法</span>
                                <RichText text={activeInboxItem.solution} />
                              </div>
                            )}
                            {activeInboxItem.antiPattern && (
                              <div className="detail-block b-anti">
                                <span className="detail-block-label">避坑提醒</span>
                                <RichText text={activeInboxItem.antiPattern} />
                              </div>
                            )}
                          </div>
                        ) : (
                          <div className="form-box">
                            <input value={activeInboxItem.title} onChange={(e) => updateInboxItem(activeInboxItem.uid, { title: e.target.value })} placeholder="标题" />
                            <input value={activeInboxItem.repoId} onChange={(e) => updateInboxItem(activeInboxItem.uid, { repoId: e.target.value })} placeholder="所属项目" />
                            <textarea value={activeInboxItem.problem} onChange={(e) => updateInboxItem(activeInboxItem.uid, { problem: e.target.value })} placeholder="场景/问题" />
                            <input value={activeInboxItem.rootCause} onChange={(e) => updateInboxItem(activeInboxItem.uid, { rootCause: e.target.value })} placeholder="根因" />
                            <textarea value={activeInboxItem.solution} onChange={(e) => updateInboxItem(activeInboxItem.uid, { solution: e.target.value })} placeholder="解法" />
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                )}
              </section>
            )}

            {/* ==================== 3. 工具与动态（Hero 概览 + 品牌工具卡） ==================== */}
            {tab === 'tools' && (
              <section key="tools" className="page-enter">
                <div className="hero-banner">
                  <div className="hero-grid">
                    <div>
                      <h2 className="hero-title">跨工具共享你的工程记忆</h2>
                      <p className="hero-desc">
                        一键接入本机 OpenCode、Codex CLI、Claude Code、CodeAgentCLI 等 AI 编程工具。写代码时自动回忆历史坑点，不再重复解释同一件事。
                      </p>
                      <div className="row">
                        <button className="btn btn-primary" onClick={() => { setTab('inbox'); scanIntoInbox(); }}>
                          <Sparkles size={14} /> 扫描本机历史
                        </button>
                        <button className="btn btn-secondary" onClick={loadToolsAndActivity}>
                          <RefreshCw size={14} /> 刷新检测
                        </button>
                      </div>
                    </div>
                    <div className="hero-kpis">
                      <div className="kpi-tile">
                        <div className="kpi-num">{connectedCount}</div>
                        <div className="kpi-label">已接入工具</div>
                      </div>
                      <div className="kpi-tile">
                        <div className="kpi-num">{memories.length}</div>
                        <div className="kpi-label">沉淀记忆</div>
                      </div>
                      <div className="kpi-tile">
                        <div className="kpi-num">{repoGroups.repos.length}</div>
                        <div className="kpi-label">覆盖项目</div>
                      </div>
                    </div>
                  </div>
                </div>

                <div className="bento-tools">
                  {(toolsData?.tools || []).map((t: any) => {
                    const b = TOOL_BRAND[t.id] || { abbr: 'AI', bg: 'var(--accent-soft)', fg: 'var(--accent)' };
                    return (
                      <div key={t.id} className="card" style={{ display: 'flex', flexDirection: 'column', justifyContent: 'space-between', gap: 14, borderColor: t.connected ? 'rgba(34,197,94,0.4)' : undefined }}>
                        <div className="row spread" style={{ alignItems: 'flex-start' }}>
                          <div className="row" style={{ gap: 11 }}>
                            <div className="tool-icon-box" style={{ background: b.bg, color: b.fg }}>{b.abbr}</div>
                            <div>
                              <strong style={{ fontSize: 14.5 }}>{t.name}</strong>
                              <div className="muted" style={{ fontSize: 12, marginTop: 2 }}>{t.mode}</div>
                            </div>
                          </div>
                          {t.connected ? (
                            <span className="pill p-green"><CheckCircle2 size={11} /> 已接入</span>
                          ) : t.installed ? (
                            <span className="pill p-repo">已安装</span>
                          ) : (
                            <span className="muted" style={{ fontSize: 11.5 }}>未安装</span>
                          )}
                        </div>
                        <div className="row spread" style={{ paddingTop: 10, borderTop: '1px solid var(--border)' }}>
                          <span className="muted" style={{ fontSize: 11, maxWidth: 160, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={t.configPath}>
                            {t.configPath}
                          </span>
                          <button
                            className={`btn btn-sm ${t.connected ? 'btn-secondary' : 'btn-primary'}`}
                            disabled={connectingId === t.id}
                            onClick={() => handleConnectTool(t.id, t.name)}
                          >
                            {connectingId === t.id ? <Loader2 size={12} className="spin" /> : null}
                            {t.connected ? '重新写入' : '一键接入'}
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>

                <div className="card" style={{ marginBottom: 18 }}>
                  <div className="row spread">
                    <div>
                      <strong style={{ fontSize: 14 }}>通用透明代理（适配任意 OpenAI / Anthropic 客户端）</strong>
                      <div className="muted" style={{ marginTop: 4 }}>
                        Base URL 指向 <code className="inline-code">{toolsData?.proxyUrl || 'http://127.0.0.1:3721/proxy/v1'}</code> 即可免插件自动注入记忆
                      </div>
                    </div>
                    <button
                      className="btn btn-secondary btn-sm"
                      onClick={() => {
                        navigator.clipboard.writeText(toolsData?.proxyUrl || 'http://127.0.0.1:3721/proxy/v1');
                        toast.success('已复制代理地址');
                      }}
                    >
                      <Copy size={13} /> 复制地址
                    </button>
                  </div>
                </div>

                <h3 style={{ margin: '0 0 10px', fontSize: 15, display: 'flex', alignItems: 'center', gap: 7 }}>
                  <Activity size={16} style={{ color: 'var(--accent)' }} /> 最近记忆动态
                </h3>
                <div className="card">
                  {(activity?.recentMemories || []).length === 0 ? (
                    <div className="muted">暂无动态</div>
                  ) : (
                    <div style={{ display: 'grid', gap: 10 }}>
                      {(activity?.recentMemories || []).slice(0, 8).map((item: any) => (
                        <div
                          key={item.id}
                          className="row spread"
                          style={{ paddingBottom: 10, borderBottom: '1px solid var(--border)', cursor: 'pointer' }}
                          onClick={() => { setTab('memories'); openDrawer(item.id, false); }}
                        >
                          <div className="row" style={{ gap: 7 }}>
                            <span className={`pill ${item.kind === 'reused' ? 'p-green' : 'p-personal'}`}>
                              {item.kind === 'reused' ? `复用 ${item.hitCount} 次` : '新沉淀'}
                            </span>
                            {item.repoId && <span className="pill p-repo">{item.repoId}</span>}
                            <strong style={{ fontSize: 13.5 }}>{item.title}</strong>
                          </div>
                          <span className="muted" style={{ fontSize: 11.5 }}>{String(item.updatedAt || '').slice(0, 16).replace('T', ' ')}</span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </section>
            )}

            {/* ==================== 4. 系统设置 ==================== */}
            {tab === 'settings' && (
              <section key="settings" className="page-enter">
                <h2 style={{ margin: '0 0 14px', fontSize: 21, fontWeight: 700, letterSpacing: '-0.02em' }}>系统设置</h2>

                <div className="segmented">
                  {(
                    [
                      ['llm', '精炼大模型', <Bot size={14} key="i1" />],
                      ['model', '语义搜索', <Cpu size={14} key="i2" />],
                      ['share', '团队分享', <Share2 size={14} key="i3" />],
                      ['privacy', '备份与诊断', <ShieldCheck size={14} key="i4" />],
                    ] as [SettingsSubTab, string, React.ReactNode][]
                  ).map(([k, label, icon]) => (
                    <button key={k} className={`seg-btn ${settingsSub === k ? 'active' : ''}`} onClick={() => setSettingsSub(k)}>
                      {settingsSub === k && <motion.div layoutId="settings-seg" className="seg-pill" transition={{ type: 'spring', stiffness: 420, damping: 32 }} />}
                      {icon} {label}
                    </button>
                  ))}
                </div>

                {settingsSub === 'llm' && (
                  <div className="card form-box" style={{ maxWidth: 760 }}>
                    <strong>精炼大模型配置（强烈推荐）</strong>
                    <div className="muted">接入本机 Ollama 或任意 OpenAI 兼容模型（DeepSeek / Qwen / GPT）后，自动把长会话精炼成高密度复盘卡片。</div>
                    <div className="form-grid">
                      <div>
                        <div className="muted" style={{ marginBottom: 5 }}>大模型精炼开关</div>
                        <select value={llmEnabled ? 'on' : 'off'} onChange={(e) => setLlmEnabled(e.target.value === 'on')}>
                          <option value="off">关闭（纯本地离线规则）</option>
                          <option value="on">开启（大模型精炼，异常自动回退）</option>
                        </select>
                      </div>
                      <div>
                        <div className="muted" style={{ marginBottom: 5 }}>模型名称</div>
                        <input value={llmModel} onChange={(e) => setLlmModel(e.target.value)} placeholder="qwen2.5-coder:7b / deepseek-chat" />
                      </div>
                      <div>
                        <div className="muted" style={{ marginBottom: 5 }}>接口地址（OpenAI 兼容 /v1）</div>
                        <input value={llmBaseUrl} onChange={(e) => setLlmBaseUrl(e.target.value)} placeholder="http://127.0.0.1:11434/v1" />
                      </div>
                      <div>
                        <div className="muted" style={{ marginBottom: 5 }}>API Key（Ollama 可留空）{llmHasKey ? ' · 已保存' : ''}</div>
                        <input type="password" value={llmApiKey} onChange={(e) => setLlmApiKey(e.target.value)} placeholder={llmHasKey ? '已保存（留空不变）' : 'sk-...'} />
                      </div>
                    </div>
                    <div>
                      <button className="btn btn-primary" onClick={saveLlmConfig}><Check size={14} /> 保存配置</button>
                    </div>
                  </div>
                )}

                {settingsSub === 'model' && (
                  <div className="card form-box" style={{ maxWidth: 760 }}>
                    <div className="muted">控制记忆检索时使用的本地向量模型（默认零依赖离线可用）。</div>
                    <div className="form-grid">
                      <div>
                        <div className="muted" style={{ marginBottom: 5 }}>向量模型来源</div>
                        <select
                          value={embProvider}
                          onChange={(e) => {
                            const p = e.target.value;
                            setEmbProvider(p);
                            if (p === 'builtin') setEmbDim(256);
                            if (p === 'onnx') { setEmbModel('bge-small-zh-v1.5'); setEmbDim(512); }
                            if (p === 'local-http') { setEmbModel('bge-m3'); setEmbDim(1024); }
                          }}
                        >
                          <option value="builtin">内置轻量向量（零依赖，默认）</option>
                          <option value="onnx">离线 ONNX 模型（BGE-small-zh）</option>
                          <option value="local-http">本机 Ollama / vLLM 服务</option>
                        </select>
                      </div>
                      <div>
                        <div className="muted" style={{ marginBottom: 5 }}>语义搜索</div>
                        <select value={embEnabled ? 'on' : 'off'} onChange={(e) => setEmbEnabled(e.target.value === 'on')}>
                          <option value="on">开启（关键词 + 语义混合）</option>
                          <option value="off">仅关键词（极省资源）</option>
                        </select>
                      </div>
                      {embProvider === 'local-http' && (
                        <>
                          <input value={embBaseUrl} onChange={(e) => setEmbBaseUrl(e.target.value)} placeholder="http://127.0.0.1:11434/v1" />
                          <input value={embModel} onChange={(e) => setEmbModel(e.target.value)} placeholder="bge-m3" />
                        </>
                      )}
                      {embProvider === 'onnx' && (
                        <>
                          <input value={embModelDir} onChange={(e) => setEmbModelDir(e.target.value)} placeholder="./models/bge-small-zh-v1.5" />
                          <input value={embModel} onChange={(e) => setEmbModel(e.target.value)} placeholder="bge-small-zh-v1.5" />
                        </>
                      )}
                    </div>
                    <div className="row">
                      <button className="btn btn-primary" onClick={saveEmbeddingConfig}>保存设置</button>
                      <button className="btn btn-secondary" onClick={async () => setEmbTestResult(await api('/embedding/test', { method: 'POST', body: JSON.stringify({}) }))}>测试速度</button>
                      <button className="btn btn-secondary" onClick={async () => {
                        const r = await api<any>('/index/rebuild', { method: 'POST' });
                        toast.success(`已重建 ${r.rebuilt} 条记忆的向量索引`);
                        loadEmbedding();
                      }}>重建索引</button>
                    </div>
                    {embTestResult && (
                      <div className="muted">
                        测试结果：{embTestResult.ok ? `正常 · ${embTestResult.dimension} 维 · ${embTestResult.latencyMs?.toFixed(2)}ms` : `失败：${embTestResult.error}`}
                      </div>
                    )}
                    {embStatus && <div className="muted">已索引向量：{embStatus.indexedVectors ?? 0} 条</div>}
                  </div>
                )}

                {settingsSub === 'share' && (
                  <div className="card form-box" style={{ maxWidth: 760 }}>
                    <div className="muted">把你验证过的经验自动脱敏（清理密钥/邮箱/内网 IP）后分享到团队或仓库共享池。</div>
                    <div className="row">
                      <input value={promId} onChange={(e) => setPromId(e.target.value)} placeholder="记忆 ID（可从右侧详情抽屉自动带入）" style={{ flex: 1 }} />
                      <select value={promTarget} onChange={(e) => setPromTarget(e.target.value as any)} style={{ width: 150 }}>
                        <option value="L2-Repo">仓库共享池</option>
                        <option value="L2-Team">团队共享池</option>
                      </select>
                      <button className="btn btn-secondary" onClick={async () => setPromPreview(await api('/promotions/preview', { method: 'POST', body: JSON.stringify({ memoryId: promId.trim(), targetPool: promTarget }) }))}>脱敏检查</button>
                      <button className="btn btn-primary" onClick={async () => {
                        await api('/promotions', { method: 'POST', body: JSON.stringify({ memoryId: promId.trim(), targetPool: promTarget }) });
                        toast.success('已提交分享申请');
                        loadPromotions();
                      }}>确认分享</button>
                    </div>
                    {promPreview && (
                      <div className="detail-block b-problem">
                        <div>{promPreview.report?.eligible ? '✓ 满足分享条件' : '✗ 尚不满足分享条件'}</div>
                        {(promPreview.report?.reasons || []).map((r: string, i: number) => (
                          <div key={i} className="muted" style={{ marginTop: 4 }}>• {r}</div>
                        ))}
                      </div>
                    )}
                    {promotions.length > 0 && <div className="muted">历史分享记录：{promotions.length} 条</div>}
                  </div>
                )}

                {settingsSub === 'privacy' && (
                  <div style={{ display: 'grid', gap: 14, maxWidth: 760 }}>
                    <div className="card form-box">
                      <strong style={{ display: 'flex', alignItems: 'center', gap: 7 }}><Database size={15} /> 本地数据备份与清理</strong>
                      <div className="muted">所有记忆默认仅保存在你本机 SQLite，不会自动上传。</div>
                      <div className="row">
                        <button className="btn btn-primary" onClick={async () => {
                          const data = await api('/privacy/export');
                          const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
                          const a = document.createElement('a');
                          a.href = URL.createObjectURL(blob);
                          a.download = 'memoria-export.json';
                          a.click();
                          toast.success('已导出 JSON 备份');
                        }}><Download size={14} /> 导出全部记忆 (JSON)</button>
                        <button className="btn btn-danger" onClick={async () => {
                          const r = await api<any>('/privacy/purge-events', { method: 'POST', body: JSON.stringify({ olderThanDays: 30 }) });
                          toast.success(`已清理 ${r.deleted} 条 30 天前日志`);
                        }}><Trash2 size={14} /> 清理 30 天前临时日志</button>
                      </div>
                    </div>

                    <div className="card">
                      <div className="row spread">
                        <div>
                          <strong style={{ display: 'flex', alignItems: 'center', gap: 7 }}><Wrench size={15} /> 高级：检索命中诊断</strong>
                          <div className="muted">仅在排查某条记忆为何未自动注入时使用</div>
                        </div>
                        <button className="btn btn-secondary btn-sm" onClick={() => setShowDiag((v) => !v)}>
                          {showDiag ? <ChevronUp size={14} /> : <ChevronDown size={14} />} {showDiag ? '收起' : '展开'}
                        </button>
                      </div>
                      {showDiag && (
                        <div className="form-box" style={{ marginTop: 12 }}>
                          <div className="row">
                            <input value={diagQuery} onChange={(e) => setDiagQuery(e.target.value)} placeholder="测试问题..." style={{ flex: 1 }} />
                            <select value={diagRepo} onChange={(e) => setDiagRepo(e.target.value)} style={{ width: 170 }}>
                              <option value="">不限定项目</option>
                              {repoGroups.repos.map(([repo]) => <option key={repo} value={repo}>{repo}</option>)}
                            </select>
                            <button className="btn btn-primary btn-sm" onClick={runDiagSearch}>诊断</button>
                          </div>
                          {diagResult && (
                            <div className="muted">
                              耗时 {diagResult.latencyMs?.toFixed(1)}ms · 命中 {diagResult.items?.length || 0} 条 · 过滤 {diagResult.filtered?.length || 0} 条
                              {(diagResult.filtered || []).map((f: any, idx: number) => (
                                <div key={idx} style={{ marginTop: 4 }}>[{f.stage}] {f.title} — {f.reason}</div>
                              ))}
                            </div>
                          )}
                        </div>
                      )}
                    </div>
                  </div>
                )}
              </section>
            )}
          </main>
        </div>
      </div>

      {/* ==================== 右侧滑出式详情与编辑大抽屉（Slide-over Drawer） ==================== */}
      <AnimatePresence>
        {drawerMemId && drawerData?.memory && (
          <>
            <motion.div
              className="drawer-backdrop"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              onClick={closeDrawer}
            />
            <motion.aside
              className="drawer-panel"
              initial={{ x: '100%' }}
              animate={{ x: 0 }}
              exit={{ x: '100%' }}
              transition={{ type: 'spring', stiffness: 360, damping: 34 }}
            >
              <div className="drawer-header">
                <div className="row" style={{ gap: 6 }}>
                  <span className={`pill ${drawerData.memory.scope?.repoId ? 'p-repo' : 'p-personal'}`}>
                    {drawerData.memory.scope?.repoId || '个人通用'}
                  </span>
                  <span className="pill p-green">{TYPE_LABEL[drawerData.memory.memoryType] || drawerData.memory.memoryType}</span>
                  <span className="muted" style={{ fontSize: 12 }}>
                    {TRUST_LABEL[drawerData.memory.trust] || drawerData.memory.trust} · v{drawerData.memory.version}
                  </span>
                </div>
                <div className="row" style={{ gap: 6 }}>
                  <button className="btn btn-secondary btn-sm" onClick={() => setDrawerEditMode((v) => !v)}>
                    <Pencil size={13} /> {drawerEditMode ? '返回阅读' : '编辑'}
                  </button>
                  <button className="btn btn-secondary btn-sm" onClick={() => generateSkill(drawerData.memory.id)}>
                    <FileCode2 size={13} /> 导出 Skill
                  </button>
                  <button className="btn btn-ghost btn-icon" onClick={closeDrawer}><X size={16} /></button>
                </div>
              </div>

              <div className="drawer-body">
                {!drawerEditMode ? (
                  <>
                    <h3 style={{ margin: 0, fontSize: 18, lineHeight: 1.4 }}>{drawerData.memory.title}</h3>

                    {drawerData.memory.problem && (
                      <div className="detail-block b-problem">
                        <span className="detail-block-label">场景 / 问题</span>
                        <RichText text={drawerData.memory.problem} />
                      </div>
                    )}
                    {drawerData.memory.rootCause && (
                      <div className="detail-block b-root">
                        <span className="detail-block-label">根因分析</span>
                        <RichText text={drawerData.memory.rootCause} />
                      </div>
                    )}
                    {drawerData.memory.solution && (
                      <div className="detail-block b-solution">
                        <span className="detail-block-label">结论 / 解法</span>
                        <RichText text={drawerData.memory.solution} />
                      </div>
                    )}
                    {drawerData.memory.antiPattern && (
                      <div className="detail-block b-anti">
                        <span className="detail-block-label">避坑提醒</span>
                        <RichText text={drawerData.memory.antiPattern} />
                      </div>
                    )}

                    <div className="row spread" style={{ paddingTop: 12, borderTop: '1px solid var(--border)' }}>
                      <div className="row">
                        <button className="btn btn-secondary btn-sm" onClick={() => handleFeedback(drawerData.memory.id, true)}>
                          <ThumbsUp size={13} /> 有用 ({drawerData.memory.positiveFeedback || 0})
                        </button>
                        <button className="btn btn-secondary btn-sm" onClick={() => handleFeedback(drawerData.memory.id, false)}>
                          <ThumbsDown size={13} /> 无用 ({drawerData.memory.negativeFeedback || 0})
                        </button>
                        <button
                          className="btn btn-secondary btn-sm"
                          onClick={() => {
                            setPromId(drawerData.memory.id);
                            setPromTarget(drawerData.memory.scope?.repoId ? 'L2-Repo' : 'L2-Team');
                            closeDrawer();
                            setSettingsSub('share');
                            setTab('settings');
                          }}
                        >
                          <Share2 size={13} /> 分享给团队
                        </button>
                      </div>
                      <button className="btn btn-danger btn-sm" onClick={() => handleDelete(drawerData.memory.id)}>
                        <Trash2 size={13} /> 删除
                      </button>
                    </div>

                    {/* 补充证据 + 记录 */}
                    <div style={{ paddingTop: 12, borderTop: '1px solid var(--border)' }}>
                      <strong style={{ fontSize: 13, display: 'block', marginBottom: 8 }}>验证证据 ({drawerData.evidence?.length || 0})</strong>
                      <div className="row" style={{ marginBottom: 10 }}>
                        <select value={evType} onChange={(e) => setEvType(e.target.value)} style={{ width: 96 }}>
                          <option value="CI">CI</option>
                          <option value="PR">PR</option>
                          <option value="REVIEW">Review</option>
                          <option value="DTS">缺陷单</option>
                        </select>
                        <input value={evSourceId} onChange={(e) => setEvSourceId(e.target.value)} placeholder="编号（如 PR-128）" style={{ width: 140 }} />
                        <input value={evSummary} onChange={(e) => setEvSummary(e.target.value)} placeholder="说明" style={{ flex: 1 }} />
                        <button className="btn btn-secondary btn-sm" onClick={() => submitEvidence(drawerData.memory.id)}>添加</button>
                      </div>
                      {(drawerData.evidence || []).map((ev: any) => (
                        <div key={ev.id} style={{ fontSize: 12.5, marginBottom: 6 }}>
                          <span className="pill p-green">{ev.sourceType}</span> <b>{ev.sourceId}</b> <span className="muted">{ev.summary}</span>
                        </div>
                      ))}
                    </div>

                    {/* 版本历史 */}
                    {(drawerData.versions || []).length > 0 && (
                      <div style={{ paddingTop: 12, borderTop: '1px solid var(--border)' }}>
                        <strong style={{ fontSize: 13, display: 'block', marginBottom: 8 }}>版本历史</strong>
                        {(drawerData.versions || []).map((v: any, idx: number) => (
                          <div key={idx} style={{ fontSize: 12.5, marginBottom: 5 }}>
                            <span className="pill p-personal">v{v.version}</span> {v.body?.title}
                          </div>
                        ))}
                      </div>
                    )}
                  </>
                ) : (
                  <div className="form-box">
                    <label className="muted">标题</label>
                    <input value={editTitle} onChange={(e) => setEditTitle(e.target.value)} />
                    <label className="muted">场景 / 问题</label>
                    <textarea value={editProblem} onChange={(e) => setEditProblem(e.target.value)} />
                    <label className="muted">根因（可选）</label>
                    <input value={editRootCause} onChange={(e) => setEditRootCause(e.target.value)} />
                    <label className="muted">结论 / 解法</label>
                    <textarea value={editSolution} onChange={(e) => setEditSolution(e.target.value)} style={{ minHeight: 110 }} />
                    <label className="muted">避坑提醒（可选）</label>
                    <input value={editAnti} onChange={(e) => setEditAnti(e.target.value)} />
                    <div className="row">
                      <button className="btn btn-primary" onClick={() => saveEdit(drawerData.memory.id)}><Check size={14} /> 保存修改</button>
                      <button className="btn btn-secondary" onClick={() => setDrawerEditMode(false)}>取消</button>
                    </div>
                  </div>
                )}
              </div>
            </motion.aside>
          </>
        )}
      </AnimatePresence>

      {/* ==================== 导出预览模态弹窗 ==================== */}
      <AnimatePresence>
        {exportPreview && (
          <motion.div className="modal-backdrop" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} onClick={() => setExportPreview(null)}>
            <motion.div
              className="modal-card"
              initial={{ opacity: 0, scale: 0.96, y: 12 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.96, y: 8 }}
              onClick={(e) => e.stopPropagation()}
            >
              <div className="row spread">
                <strong style={{ fontSize: 15, display: 'flex', alignItems: 'center', gap: 8 }}>
                  <FileCode2 size={17} style={{ color: 'var(--orange)' }} /> {exportPreview.title}
                </strong>
                <div className="row">
                  <button className="btn btn-secondary btn-sm" onClick={() => { navigator.clipboard.writeText(exportPreview.markdown); toast.success('已复制到剪贴板'); }}>
                    <Copy size={13} /> 复制
                  </button>
                  <button className="btn btn-primary btn-sm" onClick={() => {
                    const blob = new Blob([exportPreview.markdown], { type: 'text/markdown' });
                    const a = document.createElement('a');
                    a.href = URL.createObjectURL(blob);
                    a.download = exportPreview.filename;
                    a.click();
                    toast.success(`已下载 ${exportPreview.filename}`);
                  }}>
                    <Download size={13} /> 下载
                  </button>
                  <button className="btn btn-ghost btn-icon" onClick={() => setExportPreview(null)}><X size={15} /></button>
                </div>
              </div>
              <div className="modal-body"><pre>{exportPreview.markdown}</pre></div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}

function splitCsv(s: string): string[] {
  return s.split(',').map((x) => x.trim()).filter(Boolean);
}
