import React, { useEffect, useMemo, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { Toaster, toast } from 'sonner';
import {
  Activity,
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
  Pencil,
  Plug,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Share2,
  ShieldCheck,
  Sparkles,
  Terminal,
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

const PAGE_MOTION = {
  initial: { opacity: 0, y: 10 },
  animate: { opacity: 1, y: 0 },
  exit: { opacity: 0, y: -8 },
  transition: { duration: 0.22, ease: [0.22, 1, 0.36, 1] as const },
};

export default function App() {
  const [token, setToken] = useState(bootstrapToken());
  const [tokenInput, setTokenInput] = useState(token);
  const [tab, setTab] = useState<Tab>('tools');
  const [settingsSub, setSettingsSub] = useState<SettingsSubTab>('llm');
  const [error, setError] = useState<string | null>(null);

  const [dashboard, setDashboard] = useState<any>(null);
  const [memories, setMemories] = useState<Memory[]>([]);

  // 1. 工具接入与动态
  const [toolsData, setToolsData] = useState<{ proxyUrl: string; tools: any[] } | null>(null);
  const [activity, setActivity] = useState<{ recentMemories: any[]; recentSessions: any[] } | null>(null);
  const [connectingId, setConnectingId] = useState<string | null>(null);

  // 2. 待审收件箱
  const [scanSource, setScanSource] = useState('all');
  const [scanning, setScanning] = useState(false);
  const [inbox, setInbox] = useState<InboxItem[]>([]);
  const [scanMeta, setScanMeta] = useState<{ scanned: number; found: number } | null>(null);
  const [showPasteBox, setShowPasteBox] = useState(false);
  const [retroName, setRetroName] = useState('');
  const [retroRepo, setRetroRepo] = useState('');
  const [retroContent, setRetroContent] = useState('');

  // 3. 记忆库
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

  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [detailData, setDetailData] = useState<any>(null);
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

  const loadMemories = async () => {
    try {
      setError(null);
      const qs = new URLSearchParams();
      if (filterQ.trim()) qs.set('q', filterQ.trim());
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

  const handleSaveToken = () => {
    setStoredToken(tokenInput);
    setToken(tokenInput.trim());
    toast.success('已连接到本地知微 Daemon');
  };

  const handleConnectTool = async (toolId: string, toolName: string) => {
    try {
      setError(null);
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
      setError(null);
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
      if (items.length === 0) {
        toast.info(`已检查 ${res.scannedFiles} 个会话`, { description: '所有高价值经验都已经在记忆库中了。' });
      } else {
        toast.success(`发现 ${items.length} 条待审新经验`, { description: '请在收件箱逐条确认收录或忽略。' });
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
        toast.warning('未识别出明确的工程问题与解法', { description: '建议包含具体报错或最终解决步骤。' });
      } else {
        setInbox((prev) => [...items, ...prev]);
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
      setInbox((prev) => prev.filter((x) => x.uid !== item.uid));
      toast.success('已收入记忆库', { description: item.title });
      await loadMemories();
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const acceptAllInbox = async () => {
    for (const item of inbox) {
      await acceptInboxItem(item);
    }
  };

  const updateInboxItem = (uid: string, patch: Partial<InboxItem>) => {
    setInbox((prev) => prev.map((x) => (x.uid === uid ? { ...x, ...patch } : x)));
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
    toast.success('已删除该条记忆');
    await loadMemories();
  };

  const handleFeedback = async (id: string, positive: boolean) => {
    const res = await api<any>(`/memories/${id}/feedback`, {
      method: 'POST',
      body: JSON.stringify({ positive }),
    });
    if (res.autoQuarantined) {
      toast.warning('连续负反馈触发熔断，已自动暂停注入');
    } else {
      toast.success(positive ? '已标记有用，后续优先召回' : '已降低召回权重');
    }
    await loadMemories();
  };

  const handleRestore = async (id: string) => {
    await api(`/memories/${id}`, { method: 'PATCH', body: JSON.stringify({ state: 'ACTIVE' }) });
    toast.success('已恢复启用');
    await loadMemories();
  };

  const openDetail = async (id: string) => {
    if (expandedId === id) {
      setExpandedId(null);
      setDetailData(null);
      return;
    }
    try {
      const d = await api<any>(`/memories/${id}`);
      setExpandedId(id);
      setDetailData(d);
      setEditTitle(d.memory.title || '');
      setEditProblem(d.memory.problem || '');
      setEditRootCause(d.memory.rootCause || '');
      setEditSolution(d.memory.solution || '');
      setEditAnti(d.memory.antiPattern || '');
    } catch (e: any) {
      toast.error(e.message);
    }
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
      toast.success('修改已保存', { description: '版本号已递增并重新计算语义向量' });
      setDetailData(await api<any>(`/memories/${id}`));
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
      setDetailData(await api<any>(`/memories/${id}`));
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const generateSkill = async (id: string) => {
    try {
      const res = await api<any>(`/memories/${id}/synthesize-skill`, { method: 'POST' });
      setExportPreview({
        title: `可执行 Skill · ${res.slug}`,
        filename: 'SKILL.md',
        markdown: res.markdown,
      });
    } catch (e: any) {
      toast.error(e.message);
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
    } catch (e: any) {
      toast.error(e.message);
    }
  };

  const saveLlmConfig = async () => {
    try {
      await api('/llm/config', {
        method: 'POST',
        body: JSON.stringify({
          enabled: llmEnabled,
          baseUrl: llmBaseUrl.trim(),
          model: llmModel.trim(),
          apiKey: llmApiKey.trim(),
        }),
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

  const navItems: { id: Tab; label: string; icon: React.ReactNode; badge?: number; accentBadge?: boolean }[] = [
    { id: 'tools', label: '工具与动态', icon: <Plug size={16} />, badge: connectedCount || undefined },
    { id: 'inbox', label: '待审收件箱', icon: <Inbox size={16} />, badge: inbox.length || undefined, accentBadge: inbox.length > 0 },
    { id: 'memories', label: '我的记忆库', icon: <BookMarked size={16} />, badge: memories.length },
    { id: 'settings', label: '系统设置', icon: <Settings size={16} /> },
  ];

  return (
    <div className="app">
      <Toaster position="bottom-right" theme="dark" richColors closeButton />

      {/* 左侧磨砂导航栏 */}
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-logo">
            <Brain size={19} />
          </div>
          <div>
            <h1>知微 · Memoria</h1>
            <p>AI 编程记忆助手</p>
          </div>
        </div>

        <nav className="nav-list">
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
                <span className="nav-item-left">
                  {item.icon}
                  <span>{item.label}</span>
                </span>
                {item.badge !== undefined && (
                  <span className={`nav-badge ${item.accentBadge ? 'accent' : ''}`}>{item.badge}</span>
                )}
              </button>
            );
          })}
        </nav>

        <div className="sidebar-footer">
          <div className="row spread">
            <span className="row" style={{ gap: 7, color: 'var(--text)', fontWeight: 600 }}>
              <span className="live-dot" /> Daemon 运行中
            </span>
            <span style={{ fontSize: 11 }}>{dashboard ? `${(dashboard.stats.dbSizeBytes / 1024).toFixed(0)} KB` : ''}</span>
          </div>
          <div className="stat-mini-grid">
            <div className="stat-mini">
              <b>{connectedCount}</b>
              <span>已接入</span>
            </div>
            <div className="stat-mini">
              <b>{memories.length}</b>
              <span>记忆</span>
            </div>
            <div className="stat-mini">
              <b>{repoGroups.repos.length}</b>
              <span>项目</span>
            </div>
          </div>
          <div style={{ fontSize: 11, opacity: 0.78, lineHeight: 1.45 }}>
            一人踩坑，多次复用；跨工具共享记忆。
          </div>
        </div>
      </aside>

      {/* 右侧主画布 */}
      <main className="main">
        {!token && (
          <div className="banner">
            请输入本地访问 Token（运行 <code>memoria console</code> 会自动填入）：
            <div className="row" style={{ marginTop: 10 }}>
              <input value={tokenInput} onChange={(e) => setTokenInput(e.target.value)} placeholder="Bearer Token" style={{ maxWidth: 320 }} />
              <button className="btn btn-primary" onClick={handleSaveToken}>连接</button>
            </div>
          </div>
        )}
        {error && <div className="banner">{error}</div>}

        <AnimatePresence mode="wait">
          {/* ==================== 1. 工具与动态 ==================== */}
          {tab === 'tools' && (
            <motion.section key="tools" {...PAGE_MOTION}>
              <div className="page-header">
                <div>
                  <h2 className="page-title">
                    <Plug size={20} style={{ color: '#a78bfa' }} /> 工具接入与运行动态
                  </h2>
                  <p className="page-subtitle">
                    一键把你电脑上的 AI 编程工具连上知微，写代码时自动回忆历史坑点，所有工具共享同一份记忆。
                  </p>
                </div>
                <div className="row">
                  <button className="btn btn-secondary" onClick={loadToolsAndActivity}>
                    <RefreshCw size={14} /> 刷新状态
                  </button>
                  <button className="btn btn-primary" onClick={() => { setTab('inbox'); scanIntoInbox(); }}>
                    <Sparkles size={14} /> 扫描本机历史
                  </button>
                </div>
              </div>

              <div className="grid-tools">
                {(toolsData?.tools || []).map((t: any, idx: number) => (
                  <motion.div
                    key={t.id}
                    initial={{ opacity: 0, y: 12 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ delay: idx * 0.04, duration: 0.22 }}
                    className={`card card-interactive ${t.connected ? 'card-connected' : ''}`}
                    style={{ marginBottom: 0, display: 'flex', flexDirection: 'column', justifyContent: 'space-between', gap: 12 }}
                  >
                    <div>
                      <div className="row spread" style={{ marginBottom: 8 }}>
                        <strong style={{ fontSize: 15, display: 'flex', alignItems: 'center', gap: 7 }}>
                          <Terminal size={15} style={{ color: t.connected ? '#4ade80' : '#93c5fd' }} />
                          {t.name}
                        </strong>
                        {t.connected ? (
                          <span className="pill p-green"><CheckCircle2 size={12} /> 已接入</span>
                        ) : t.installed ? (
                          <span className="pill p-repo">已安装 · 待接入</span>
                        ) : (
                          <span className="muted" style={{ fontSize: 11.5 }}>未检测到</span>
                        )}
                      </div>
                      <div className="muted" style={{ fontSize: 12.5 }}>{t.mode}</div>
                    </div>
                    <div className="row spread" style={{ paddingTop: 10, borderTop: '1px solid var(--border)' }}>
                      <span className="muted" style={{ fontSize: 11, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', maxWidth: 165 }} title={t.configPath}>
                        {t.configPath}
                      </span>
                      <button
                        className={`btn btn-sm ${t.connected ? 'btn-secondary' : 'btn-primary'}`}
                        disabled={connectingId === t.id}
                        onClick={() => handleConnectTool(t.id, t.name)}
                      >
                        {connectingId === t.id ? <Loader2 size={13} className="spin" /> : null}
                        {connectingId === t.id ? '写入中...' : t.connected ? '重新写入' : '一键接入'}
                      </button>
                    </div>
                  </motion.div>
                ))}
              </div>

              <div className="card card-accent" style={{ marginBottom: 22 }}>
                <div className="row spread">
                  <div>
                    <strong style={{ display: 'flex', alignItems: 'center', gap: 7 }}>
                      <Cpu size={15} style={{ color: '#c4b5fd' }} /> 通用透明代理（适配任意 OpenAI / Anthropic 客户端）
                    </strong>
                    <div className="muted" style={{ marginTop: 6 }}>
                      将任意客户端的 Base URL 指向 <code>{toolsData?.proxyUrl || 'http://127.0.0.1:3721/proxy/v1'}</code>，即可免插件无感注入记忆。
                    </div>
                  </div>
                  <button
                    className="btn btn-secondary"
                    onClick={() => {
                      navigator.clipboard.writeText(toolsData?.proxyUrl || 'http://127.0.0.1:3721/proxy/v1');
                      toast.success('已复制代理地址');
                    }}
                  >
                    <Copy size={14} /> 复制地址
                  </button>
                </div>
              </div>

              <div className="row spread" style={{ marginBottom: 10 }}>
                <h3 style={{ margin: 0, fontSize: 15, display: 'flex', alignItems: 'center', gap: 7 }}>
                  <Activity size={16} style={{ color: '#60a5fa' }} /> 最近记忆动态
                </h3>
                <button className="btn btn-ghost btn-sm" onClick={() => setTab('memories')}>查看全部记忆 →</button>
              </div>
              <div className="card">
                {(activity?.recentMemories || []).length === 0 ? (
                  <div className="empty-state" style={{ padding: '24px 12px' }}>
                    <div className="muted">还没有记忆动态，点右上角「扫描本机历史」开始沉淀第一批经验吧。</div>
                  </div>
                ) : (
                  <div style={{ display: 'grid', gap: 10 }}>
                    {(activity?.recentMemories || []).map((item: any) => (
                      <div key={item.id} className="row spread" style={{ borderBottom: '1px solid var(--border)', paddingBottom: 10 }}>
                        <div className="row" style={{ gap: 7 }}>
                          <span className={`pill ${item.kind === 'reused' ? 'p-green' : 'p-personal'}`}>
                            {item.kind === 'reused' ? `已复用 ${item.hitCount} 次` : '新沉淀'}
                          </span>
                          {item.repoId && <span className="pill p-repo"><FolderGit2 size={11} /> {item.repoId}</span>}
                          <strong style={{ fontSize: 13.5 }}>{item.title}</strong>
                        </div>
                        <span className="muted" style={{ fontSize: 11.5 }}>
                          {String(item.updatedAt || '').slice(0, 16).replace('T', ' ')}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </motion.section>
          )}

          {/* ==================== 2. 待审收件箱 ==================== */}
          {tab === 'inbox' && (
            <motion.section key="inbox" {...PAGE_MOTION}>
              <div className="page-header">
                <div>
                  <h2 className="page-title">
                    <Inbox size={20} style={{ color: '#a78bfa' }} /> 待审收件箱
                  </h2>
                  <p className="page-subtitle">
                    扫描历史会话后先放进收件箱，像审 PR 一样快速决定「收录」或「忽略」，保持正式记忆库干净高质。
                  </p>
                </div>
                <button className="btn btn-secondary" onClick={() => setShowPasteBox((v) => !v)}>
                  <Plus size={14} /> {showPasteBox ? '收起粘贴框' : '粘贴对话提炼'}
                </button>
              </div>

              <div className="card">
                <div className="row">
                  <select value={scanSource} onChange={(e) => setScanSource(e.target.value)} style={{ maxWidth: 320 }}>
                    <option value="all">全部本机工具（OpenCode / Codex / Claude / CodeAgent / Antigravity）</option>
                    <option value="opencode">仅扫描 OpenCode（opencode.db）</option>
                    <option value="codex">仅扫描 Codex CLI（~/.codex）</option>
                    <option value="claude">仅扫描 Claude Code（~/.claude）</option>
                    <option value="codeagent">仅扫描 CodeAgentCLI（~/.cac）</option>
                    <option value="antigravity">仅扫描 Antigravity</option>
                  </select>
                  <button className="btn btn-primary" disabled={scanning} onClick={scanIntoInbox}>
                    {scanning ? <Loader2 size={14} className="spin" /> : <Sparkles size={14} />}
                    {scanning ? '正在扫描分析...' : '扫描本机历史到收件箱'}
                  </button>
                  {inbox.length > 0 && (
                    <button className="btn btn-secondary" onClick={acceptAllInbox}>
                      <Check size={14} /> 全部收录 ({inbox.length})
                    </button>
                  )}
                </div>
                {scanMeta && (
                  <div className="muted" style={{ marginTop: 10 }}>
                    最近扫描：检查 {scanMeta.scanned} 个会话文件，筛出 {scanMeta.found} 条高信号候选（已自动去重并过滤过程废话）。
                  </div>
                )}
              </div>

              <AnimatePresence>
                {showPasteBox && (
                  <motion.div
                    initial={{ opacity: 0, height: 0 }}
                    animate={{ opacity: 1, height: 'auto' }}
                    exit={{ opacity: 0, height: 0 }}
                    style={{ overflow: 'hidden' }}
                  >
                    <div className="card card-accent form-box">
                      <strong>粘贴一段对话或排障记录，提炼到收件箱</strong>
                      <div className="form-grid">
                        <input value={retroName} onChange={(e) => setRetroName(e.target.value)} placeholder="标题（可选）" />
                        <input value={retroRepo} onChange={(e) => setRetroRepo(e.target.value)} placeholder="所属项目（可选）" />
                      </div>
                      <textarea
                        value={retroContent}
                        onChange={(e) => setRetroContent(e.target.value)}
                        placeholder="把任意聊天记录、终端报错和解决过程粘贴到这里..."
                        style={{ minHeight: 120 }}
                      />
                      <div>
                        <button className="btn btn-primary" onClick={extractPasteToInbox}>
                          <Sparkles size={14} /> 提炼到收件箱
                        </button>
                      </div>
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>

              {inbox.length === 0 ? (
                <div className="card empty-state">
                  <div className="empty-icon"><Inbox size={24} /></div>
                  <strong style={{ fontSize: 16 }}>收件箱已清空</strong>
                  <div className="muted" style={{ maxWidth: 420 }}>
                    点击下方按钮，从你本机的 OpenCode / Codex / Claude / CodeAgentCLI 历史会话中挖掘尚未沉淀的新经验。
                  </div>
                  <button className="btn btn-primary" style={{ marginTop: 6 }} disabled={scanning} onClick={scanIntoInbox}>
                    {scanning ? <Loader2 size={14} className="spin" /> : <Sparkles size={14} />}
                    立即扫描本机历史
                  </button>
                </div>
              ) : (
                <AnimatePresence>
                  {inbox.map((item) => (
                    <motion.div
                      key={item.uid}
                      layout
                      initial={{ opacity: 0, y: 12 }}
                      animate={{ opacity: 1, y: 0 }}
                      exit={{ opacity: 0, x: 36, scale: 0.97 }}
                      transition={{ duration: 0.2 }}
                      className="card card-interactive"
                    >
                      <div className="row spread" style={{ alignItems: 'flex-start', gap: 12 }}>
                        <div style={{ flex: 1 }}>
                          <div className="row" style={{ gap: 6, marginBottom: 8 }}>
                            <span className="pill p-repo">{item.source}</span>
                            <span className="pill p-personal">{item.repoId ? `项目：${item.repoId}` : '个人通用'}</span>
                            <span className="pill p-green">{TYPE_LABEL[item.memoryType] || item.memoryType}</span>
                          </div>
                          <strong style={{ fontSize: 15.5 }}>{item.title}</strong>
                        </div>
                        <div className="row" style={{ flexShrink: 0 }}>
                          <button className="btn btn-primary btn-sm" onClick={() => acceptInboxItem(item)}>
                            <Check size={13} /> 收录
                          </button>
                          <button className="btn btn-secondary btn-sm" onClick={() => updateInboxItem(item.uid, { editing: !item.editing })}>
                            <Pencil size={13} /> {item.editing ? '收起' : '微调'}
                          </button>
                          <button className="btn btn-danger btn-sm" onClick={() => setInbox((prev) => prev.filter((x) => x.uid !== item.uid))}>
                            <X size={13} /> 忽略
                          </button>
                        </div>
                      </div>

                      {!item.editing ? (
                        <div className="mem-fields">
                          {item.problem && <div className="mem-field f-problem"><span className="mem-field-label">问题</span>{item.problem}</div>}
                          {item.rootCause && <div className="mem-field f-root"><span className="mem-field-label">根因</span>{item.rootCause}</div>}
                          {item.solution && <div className="mem-field f-solution"><span className="mem-field-label">解法</span>{item.solution}</div>}
                          {item.antiPattern && <div className="mem-field f-anti"><span className="mem-field-label">避坑</span>{item.antiPattern}</div>}
                        </div>
                      ) : (
                        <div className="form-box" style={{ marginTop: 12 }}>
                          <input value={item.title} onChange={(e) => updateInboxItem(item.uid, { title: e.target.value })} placeholder="标题" />
                          <input value={item.repoId} onChange={(e) => updateInboxItem(item.uid, { repoId: e.target.value })} placeholder="所属项目（留空为通用）" />
                          <textarea value={item.problem} onChange={(e) => updateInboxItem(item.uid, { problem: e.target.value })} placeholder="场景/问题" />
                          <input value={item.rootCause} onChange={(e) => updateInboxItem(item.uid, { rootCause: e.target.value })} placeholder="根因（可选）" />
                          <textarea value={item.solution} onChange={(e) => updateInboxItem(item.uid, { solution: e.target.value })} placeholder="结论/解法" />
                          <div>
                            <button className="btn btn-primary btn-sm" onClick={() => acceptInboxItem(item)}>
                              <Check size={13} /> 保存并收入记忆库
                            </button>
                          </div>
                        </div>
                      )}
                    </motion.div>
                  ))}
                </AnimatePresence>
              )}
            </motion.section>
          )}

          {/* ==================== 3. 记忆库 ==================== */}
          {tab === 'memories' && (
            <motion.section key="memories" {...PAGE_MOTION}>
              <div className="page-header">
                <div>
                  <h2 className="page-title">
                    <BookMarked size={20} style={{ color: '#a78bfa' }} /> 我的记忆库
                  </h2>
                  <p className="page-subtitle">
                    按项目沉淀的高价值工程经验，支持随时编辑、补充验证证据，或一键导出为 Skill 与项目 AGENTS.md。
                  </p>
                </div>
                <div className="row">
                  <button className="btn btn-secondary" onClick={exportAgentsMd}>
                    <FileText size={14} /> 导出 AGENTS.md
                  </button>
                  <button className="btn btn-primary" onClick={() => setShowCreateForm((v) => !v)}>
                    <Plus size={14} /> {showCreateForm ? '收起表单' : '手动记一条'}
                  </button>
                </div>
              </div>

              <AnimatePresence>
                {showCreateForm && (
                  <motion.div
                    initial={{ opacity: 0, height: 0 }}
                    animate={{ opacity: 1, height: 'auto' }}
                    exit={{ opacity: 0, height: 0 }}
                    style={{ overflow: 'hidden' }}
                  >
                    <div className="card card-accent form-box">
                      <strong>手动记录一条经验</strong>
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
                        <input value={techStack} onChange={(e) => setTechStack(e.target.value)} placeholder="技术栈（可选）" />
                      </div>
                      <textarea value={problem} onChange={(e) => setProblem(e.target.value)} placeholder="遇到什么问题 / 什么场景？" />
                      <textarea value={solution} onChange={(e) => setSolution(e.target.value)} placeholder="最终解法 / 下次怎么做？" />
                      <div className="row">
                        <button className="btn btn-primary" onClick={handleCreate}>保存</button>
                        <button className="btn btn-secondary" onClick={() => setShowCreateForm(false)}>取消</button>
                      </div>
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>

              {/* 搜索 + 项目筛选栏 */}
              <div className="card" style={{ padding: 14 }}>
                <div className="row" style={{ marginBottom: 12 }}>
                  <div className="input-wrap">
                    <Search size={15} className="input-icon" />
                    <input
                      className="input-with-icon"
                      value={filterQ}
                      onChange={(e) => setFilterQ(e.target.value)}
                      onKeyDown={(e) => e.key === 'Enter' && loadMemories()}
                      placeholder="按关键词搜索记忆..."
                    />
                  </div>
                  <select value={selectedType} onChange={(e) => setSelectedType(e.target.value)} style={{ width: 130 }}>
                    <option value="ALL">全部类型</option>
                    <option value="TROUBLESHOOTING">排障</option>
                    <option value="EXPERIENCE">经验</option>
                    <option value="CONSTRAINT">规范</option>
                    <option value="PREFERENCE">偏好</option>
                  </select>
                  <button className="btn btn-secondary" onClick={loadMemories}>搜索</button>
                  {filterQ && (
                    <button className="btn btn-ghost" onClick={() => { setFilterQ(''); setTimeout(loadMemories, 0); }}>清空</button>
                  )}
                </div>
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
              </div>

              {visibleMemories.map((m, idx) => (
                <motion.div
                  key={m.id}
                  layout
                  initial={{ opacity: 0, y: 10 }}
                  animate={{ opacity: 1, y: 0 }}
                  transition={{ delay: Math.min(idx * 0.03, 0.25), duration: 0.2 }}
                  className="card card-interactive"
                >
                  <div className="row spread" style={{ alignItems: 'flex-start', gap: 12 }}>
                    <div style={{ flex: 1 }}>
                      <div className="row" style={{ gap: 6, marginBottom: 8 }}>
                        <span className={`pill ${m.scope?.repoId ? 'p-repo' : 'p-personal'}`}>
                          {m.scope?.repoId ? <><FolderGit2 size={11} /> {m.scope.repoId}</> : '个人通用'}
                        </span>
                        <span className="pill p-green">{TYPE_LABEL[m.memoryType] || m.memoryType}</span>
                        <span className="muted" style={{ fontSize: 12 }}>
                          {TRUST_LABEL[m.trust] || m.trust} · v{m.version} · 已复用 {m.hitCount} 次
                        </span>
                        {m.state === 'QUARANTINED' && <span className="pill p-red">已暂停注入</span>}
                      </div>
                      <div style={{ fontSize: 15.5, fontWeight: 600 }}>{m.title}</div>
                    </div>
                    <div className="row" style={{ flexShrink: 0, gap: 6 }}>
                      <button className="btn btn-secondary btn-sm" onClick={() => handleFeedback(m.id, true)} title="标记有用">
                        <ThumbsUp size={12} /> {m.positiveFeedback || 0}
                      </button>
                      <button className="btn btn-secondary btn-sm" onClick={() => handleFeedback(m.id, false)} title="标记无用">
                        <ThumbsDown size={12} /> {m.negativeFeedback || 0}
                      </button>
                      {m.state === 'QUARANTINED' && (
                        <button className="btn btn-primary btn-sm" onClick={() => handleRestore(m.id)}>恢复</button>
                      )}
                      <button className="btn btn-secondary btn-sm" onClick={() => openDetail(m.id)}>
                        <Pencil size={12} /> {expandedId === m.id ? '收起' : '编辑'}
                      </button>
                      <button className="btn btn-secondary btn-sm" onClick={() => generateSkill(m.id)}>
                        <FileCode2 size={12} /> Skill
                      </button>
                      <button className="btn btn-danger btn-sm" onClick={() => handleDelete(m.id)} title="删除">
                        <Trash2 size={12} />
                      </button>
                    </div>
                  </div>

                  <div className="mem-fields">
                    {m.problem && <div className="mem-field f-problem"><span className="mem-field-label">问题</span>{m.problem}</div>}
                    {m.rootCause && <div className="mem-field f-root"><span className="mem-field-label">根因</span>{m.rootCause}</div>}
                    {m.solution && <div className="mem-field f-solution"><span className="mem-field-label">解法</span>{m.solution}</div>}
                    {m.antiPattern && <div className="mem-field f-anti"><span className="mem-field-label">避坑</span>{m.antiPattern}</div>}
                  </div>

                  <AnimatePresence>
                    {expandedId === m.id && detailData && (
                      <motion.div
                        initial={{ opacity: 0, height: 0 }}
                        animate={{ opacity: 1, height: 'auto' }}
                        exit={{ opacity: 0, height: 0 }}
                        style={{ overflow: 'hidden' }}
                      >
                        <div style={{ marginTop: 14, paddingTop: 14, borderTop: '1px solid var(--border)' }}>
                          <div className="form-box">
                            <input value={editTitle} onChange={(e) => setEditTitle(e.target.value)} placeholder="标题" />
                            <textarea value={editProblem} onChange={(e) => setEditProblem(e.target.value)} placeholder="场景 / 问题" />
                            <input value={editRootCause} onChange={(e) => setEditRootCause(e.target.value)} placeholder="根因（可选）" />
                            <textarea value={editSolution} onChange={(e) => setEditSolution(e.target.value)} placeholder="结论 / 解法" />
                            <input value={editAnti} onChange={(e) => setEditAnti(e.target.value)} placeholder="避坑提醒（可选）" />
                            <div className="row">
                              <button className="btn btn-primary btn-sm" onClick={() => saveEdit(m.id)}>
                                <Check size={13} /> 保存修改
                              </button>
                              <button
                                className="btn btn-secondary btn-sm"
                                onClick={() => {
                                  setPromId(m.id);
                                  setPromTarget(m.scope?.repoId ? 'L2-Repo' : 'L2-Team');
                                  setSettingsSub('share');
                                  setTab('settings');
                                }}
                              >
                                <Share2 size={13} /> 分享给团队
                              </button>
                            </div>
                          </div>

                          <div style={{ marginTop: 14 }}>
                            <div className="muted" style={{ marginBottom: 6 }}>补充验证来源（CI / PR / Review / 缺陷单）</div>
                            <div className="row">
                              <select value={evType} onChange={(e) => setEvType(e.target.value)} style={{ width: 110 }}>
                                <option value="CI">CI</option>
                                <option value="PR">PR</option>
                                <option value="REVIEW">Review</option>
                                <option value="DTS">缺陷单</option>
                                <option value="ADR">架构决策</option>
                              </select>
                              <input value={evSourceId} onChange={(e) => setEvSourceId(e.target.value)} placeholder="编号（如 PR-128）" style={{ width: 170 }} />
                              <input value={evSummary} onChange={(e) => setEvSummary(e.target.value)} placeholder="验证说明" style={{ flex: 1 }} />
                              <button className="btn btn-secondary btn-sm" onClick={() => submitEvidence(m.id)}>添加</button>
                            </div>
                          </div>

                          <div className="form-grid" style={{ marginTop: 12 }}>
                            <div className="card" style={{ marginBottom: 0, padding: 12 }}>
                              <strong style={{ fontSize: 12.5 }}>验证记录 ({detailData.evidence?.length || 0})</strong>
                              {(detailData.evidence || []).length === 0 ? (
                                <div className="muted" style={{ marginTop: 6 }}>暂无验证记录</div>
                              ) : (
                                (detailData.evidence || []).map((ev: any) => (
                                  <div key={ev.id} style={{ fontSize: 12, marginTop: 6 }}>
                                    <span className="pill p-green">{ev.sourceType}</span> <b>{ev.sourceId}</b> {ev.summary}
                                  </div>
                                ))
                              )}
                            </div>
                            <div className="card" style={{ marginBottom: 0, padding: 12 }}>
                              <strong style={{ fontSize: 12.5 }}>版本历史 ({detailData.versions?.length || 0})</strong>
                              {(detailData.versions || []).length === 0 ? (
                                <div className="muted" style={{ marginTop: 6 }}>当前为 v{m.version}</div>
                              ) : (
                                (detailData.versions || []).map((v: any, i: number) => (
                                  <div key={i} style={{ fontSize: 12, marginTop: 6 }}>
                                    <span className="pill p-personal">v{v.version}</span> {v.body?.title || m.title}
                                  </div>
                                ))
                              )}
                            </div>
                          </div>
                        </div>
                      </motion.div>
                    )}
                  </AnimatePresence>
                </motion.div>
              ))}
            </motion.section>
          )}

          {/* ==================== 4. 系统设置 ==================== */}
          {tab === 'settings' && (
            <motion.section key="settings" {...PAGE_MOTION}>
              <div className="page-header">
                <div>
                  <h2 className="page-title">
                    <Settings size={20} style={{ color: '#a78bfa' }} /> 系统设置
                  </h2>
                  <p className="page-subtitle">配置精炼大模型、本地向量检索、团队脱敏分享与数据备份。</p>
                </div>
              </div>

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
                    {settingsSub === k && (
                      <motion.div layoutId="settings-seg" className="seg-pill" transition={{ type: 'spring', stiffness: 420, damping: 32 }} />
                    )}
                    {icon} {label}
                  </button>
                ))}
              </div>

              {settingsSub === 'llm' && (
                <div className="card form-box">
                  <strong>配置精炼大模型（强烈推荐）</strong>
                  <div className="muted">
                    接入本机 Ollama 或任意 OpenAI 兼容模型（DeepSeek / Qwen / GPT 等）后，会自动把长会话精炼成高密度复盘卡片；未配置时自动使用本地规则引擎。
                  </div>
                  <div className="form-grid">
                    <div>
                      <div className="muted" style={{ marginBottom: 5 }}>大模型精炼开关</div>
                      <select value={llmEnabled ? 'on' : 'off'} onChange={(e) => setLlmEnabled(e.target.value === 'on')}>
                        <option value="off">关闭（纯本地离线规则）</option>
                        <option value="on">开启（大模型精炼，异常自动回退规则）</option>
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
                      <div className="muted" style={{ marginBottom: 5 }}>API Key（本机 Ollama 可留空）{llmHasKey ? ' · 已保存' : ''}</div>
                      <input type="password" value={llmApiKey} onChange={(e) => setLlmApiKey(e.target.value)} placeholder={llmHasKey ? '已保存（留空不变）' : 'sk-...'} />
                    </div>
                  </div>
                  <div>
                    <button className="btn btn-primary" onClick={saveLlmConfig}><Check size={14} /> 保存配置</button>
                  </div>
                </div>
              )}

              {settingsSub === 'model' && (
                <div className="card form-box">
                  <div className="muted">控制记忆检索时使用的本地向量模型（默认内置零依赖轻量向量，全离线运行）。</div>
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
                <div className="card form-box">
                  <div className="muted">将个人验证过的经验自动脱敏（清理密钥/邮箱/内网 IP）后分享到团队或仓库共享池。</div>
                  <div className="row">
                    <input value={promId} onChange={(e) => setPromId(e.target.value)} placeholder="记忆 ID（可从记忆库编辑面板自动带入）" style={{ flex: 1 }} />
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
                    <div className="card" style={{ marginTop: 6, marginBottom: 0 }}>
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
                <div style={{ display: 'grid', gap: 14 }}>
                  <div className="card form-box">
                    <strong style={{ display: 'flex', alignItems: 'center', gap: 7 }}>
                      <Database size={15} style={{ color: '#60a5fa' }} /> 本地数据备份与清理
                    </strong>
                    <div className="muted">
                      所有记忆默认仅保存在你的本机 SQLite（{dashboard ? `${(dashboard.stats.dbSizeBytes / 1024).toFixed(1)} KB` : '-'}），不会自动上传。
                    </div>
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
                        toast.success(`已清理 ${r.deleted} 条 30 天前的临时日志`);
                      }}><Trash2 size={14} /> 清理 30 天前临时日志</button>
                    </div>
                  </div>

                  <div className="card">
                    <div className="row spread">
                      <div>
                        <strong style={{ display: 'flex', alignItems: 'center', gap: 7 }}>
                          <Wrench size={15} style={{ color: 'var(--muted)' }} /> 高级：检索命中诊断（开发者排错用）
                        </strong>
                        <div className="muted">仅在怀疑某条记忆为什么没被自动注入时使用</div>
                      </div>
                      <button className="btn btn-secondary btn-sm" onClick={() => setShowDiag((v) => !v)}>
                        {showDiag ? <ChevronUp size={14} /> : <ChevronDown size={14} />}
                        {showDiag ? '收起' : '展开'}
                      </button>
                    </div>
                    <AnimatePresence>
                      {showDiag && (
                        <motion.div
                          initial={{ opacity: 0, height: 0 }}
                          animate={{ opacity: 1, height: 'auto' }}
                          exit={{ opacity: 0, height: 0 }}
                          style={{ overflow: 'hidden' }}
                        >
                          <div className="form-box" style={{ marginTop: 12 }}>
                            <div className="row">
                              <input value={diagQuery} onChange={(e) => setDiagQuery(e.target.value)} placeholder="输入测试问题..." style={{ flex: 1 }} />
                              <select value={diagRepo} onChange={(e) => setDiagRepo(e.target.value)} style={{ width: 180 }}>
                                <option value="">不限定项目</option>
                                {repoGroups.repos.map(([repo]) => <option key={repo} value={repo}>{repo}</option>)}
                              </select>
                              <button className="btn btn-primary btn-sm" onClick={runDiagSearch}>诊断</button>
                            </div>
                            {diagResult && (
                              <div style={{ fontSize: 12.5 }}>
                                <div className="muted">耗时 {diagResult.latencyMs?.toFixed(1)}ms · 命中 {diagResult.items?.length || 0} 条 · 过滤 {diagResult.filtered?.length || 0} 条</div>
                                {(diagResult.filtered || []).map((f: any, idx: number) => (
                                  <div key={idx} className="muted" style={{ marginTop: 4 }}>[{f.stage}] {f.title} — {f.reason}</div>
                                ))}
                              </div>
                            )}
                          </div>
                        </motion.div>
                      )}
                    </AnimatePresence>
                  </div>
                </div>
              )}
            </motion.section>
          )}
        </AnimatePresence>
      </main>

      {/* 优雅的毛玻璃导出预览弹窗（SKILL.md / AGENTS.md） */}
      <AnimatePresence>
        {exportPreview && (
          <motion.div
            className="modal-backdrop"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={() => setExportPreview(null)}
          >
            <motion.div
              className="modal-card"
              initial={{ opacity: 0, scale: 0.95, y: 12 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.96, y: 8 }}
              transition={{ duration: 0.2 }}
              onClick={(e) => e.stopPropagation()}
            >
              <div className="row spread">
                <strong style={{ fontSize: 15, display: 'flex', alignItems: 'center', gap: 8 }}>
                  <FileCode2 size={17} style={{ color: '#fbbf24' }} /> {exportPreview.title}
                </strong>
                <div className="row">
                  <button
                    className="btn btn-secondary btn-sm"
                    onClick={() => {
                      navigator.clipboard.writeText(exportPreview.markdown);
                      toast.success('已复制到剪贴板');
                    }}
                  >
                    <Copy size={13} /> 复制
                  </button>
                  <button
                    className="btn btn-primary btn-sm"
                    onClick={() => {
                      const blob = new Blob([exportPreview.markdown], { type: 'text/markdown' });
                      const a = document.createElement('a');
                      a.href = URL.createObjectURL(blob);
                      a.download = exportPreview.filename;
                      a.click();
                      toast.success(`已下载 ${exportPreview.filename}`);
                    }}
                  >
                    <Download size={13} /> 下载 {exportPreview.filename}
                  </button>
                  <button className="btn btn-ghost btn-sm" onClick={() => setExportPreview(null)}>
                    <X size={15} />
                  </button>
                </div>
              </div>
              <div className="modal-body">
                <pre>{exportPreview.markdown}</pre>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

function splitCsv(s: string): string[] {
  return s.split(',').map((x) => x.trim()).filter(Boolean);
}
