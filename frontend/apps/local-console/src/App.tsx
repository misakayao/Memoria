import React, { useEffect, useMemo, useState } from 'react';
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

export default function App() {
  const [token, setToken] = useState(bootstrapToken());
  const [tokenInput, setTokenInput] = useState(token);
  const [tab, setTab] = useState<Tab>('tools');
  const [settingsSub, setSettingsSub] = useState<SettingsSubTab>('llm');
  const [error, setError] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  // 全局基础数据
  const [dashboard, setDashboard] = useState<any>(null);
  const [memories, setMemories] = useState<Memory[]>([]);

  // 1. 工具接入与实时动态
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

  // 高级诊断（藏在设置-备份与诊断底部）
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
      const [t, act] = await Promise.all([
        api<any>('/tools/status'),
        api<any>('/activity'),
      ]);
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

  const handleSaveToken = () => {
    setStoredToken(tokenInput);
    setToken(tokenInput.trim());
  };

  // 工具一键接入
  const handleConnectTool = async (toolId: string, toolName: string) => {
    try {
      setError(null);
      setConnectingId(toolId);
      const res = await api<any>('/tools/connect', {
        method: 'POST',
        body: JSON.stringify({ toolId }),
      });
      setToast(`${toolName} 接入成功！${res.message}（重启该工具后生效）`);
      await loadToolsAndActivity();
    } catch (e: any) {
      setError(e.message);
    } finally {
      setConnectingId(null);
    }
  };

  // 扫描本机历史进入收件箱（不直接入库，由用户挑选）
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
        setToast(`已检查 ${res.scannedFiles} 个会话，所有高价值经验都已经在记忆库里了（无新增重复）。`);
      } else {
        setToast(`扫描完成：发现 ${items.length} 条待审新经验，请逐条确认收录或忽略。`);
      }
    } catch (e: any) {
      setError(e.message);
    } finally {
      setScanning(false);
    }
  };

  // 粘贴文本提炼进入收件箱
  const extractPasteToInbox = async () => {
    if (!retroContent.trim()) return;
    try {
      setError(null);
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
        setToast('未从粘贴内容中识别出明确的工程问题与解法，请补充具体报错或解决步骤。');
      } else {
        setInbox((prev) => [...items, ...prev]);
        setRetroContent('');
        setShowPasteBox(false);
        setToast(`已提炼 ${items.length} 条候选经验放入收件箱`);
      }
    } catch (e: any) {
      setError(e.message);
    }
  };

  const acceptInboxItem = async (item: InboxItem) => {
    try {
      setError(null);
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
      setToast(`已收入记忆库：${item.title}`);
      await loadMemories();
    } catch (e: any) {
      setError(e.message);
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

  // 记忆库操作
  const handleCreate = async () => {
    if (!title.trim() && !problem.trim()) {
      setError('请至少填写标题或问题描述');
      return;
    }
    try {
      setError(null);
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
      setToast('已存入记忆库');
      await loadMemories();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const handleDelete = async (id: string) => {
    await api(`/memories/${id}`, { method: 'DELETE' });
    setToast('已删除');
    await loadMemories();
  };

  const handleFeedback = async (id: string, positive: boolean) => {
    const res = await api<any>(`/memories/${id}/feedback`, {
      method: 'POST',
      body: JSON.stringify({ positive }),
    });
    setToast(res.autoQuarantined ? '连续负反馈，已自动暂停注入' : positive ? '已标记有用' : '已降低召回权重');
    await loadMemories();
  };

  const handleRestore = async (id: string) => {
    await api(`/memories/${id}`, { method: 'PATCH', body: JSON.stringify({ state: 'ACTIVE' }) });
    setToast('已恢复启用');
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
      setError(e.message);
    }
  };

  const saveEdit = async (id: string) => {
    try {
      setError(null);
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
      setToast('修改已保存，语义索引已同步更新');
      setDetailData(await api<any>(`/memories/${id}`));
      await loadMemories();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const submitEvidence = async (id: string) => {
    if (!evSourceId.trim()) return;
    try {
      setError(null);
      await api(`/memories/${id}/evidence`, {
        method: 'POST',
        body: JSON.stringify({ sourceType: evType, sourceId: evSourceId.trim(), summary: evSummary.trim() || undefined }),
      });
      setEvSourceId('');
      setEvSummary('');
      setToast('已补充验证证据');
      setDetailData(await api<any>(`/memories/${id}`));
    } catch (e: any) {
      setError(e.message);
    }
  };

  const generateSkill = async (id: string) => {
    try {
      setError(null);
      const res = await api<any>(`/memories/${id}/synthesize-skill`, { method: 'POST' });
      setExportPreview({
        title: `已生成可执行 Skill：${res.slug}`,
        filename: 'SKILL.md',
        markdown: res.markdown,
      });
    } catch (e: any) {
      setError(e.message);
    }
  };

  const exportAgentsMd = async () => {
    try {
      setError(null);
      const res = await api<any>('/export/agents-md', {
        method: 'POST',
        body: JSON.stringify({ repoId: selectedRepo === 'ALL' ? null : selectedRepo }),
      });
      setExportPreview({
        title: `已生成 AGENTS.md（含 ${res.count} 条有效记忆，可直接放入项目根目录）`,
        filename: 'AGENTS.md',
        markdown: res.markdown,
      });
    } catch (e: any) {
      setError(e.message);
    }
  };

  // 设置操作
  const saveLlmConfig = async () => {
    try {
      setError(null);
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
      setToast('精炼大模型配置已保存');
      await loadLlmConfig();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const saveEmbeddingConfig = async () => {
    try {
      setError(null);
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
      setToast('语义搜索配置已保存并热生效');
      await loadEmbedding();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const runDiagSearch = async () => {
    if (!diagQuery.trim()) return;
    try {
      setError(null);
      setDiagResult(
        await api('/search/explain', {
          method: 'POST',
          body: JSON.stringify({ query: diagQuery.trim(), repoId: diagRepo.trim() || undefined }),
        })
      );
    } catch (e: any) {
      setError(e.message);
    }
  };

  const connectedCount = useMemo(
    () => (toolsData?.tools || []).filter((t) => t.connected).length,
    [toolsData]
  );

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <h1>知微 · Memoria</h1>
          <p>AI 编程记忆助手</p>
        </div>
        <nav>
          {(
            [
              ['tools', '🔌 工具与动态'],
              ['inbox', `📥 待审收件箱${inbox.length > 0 ? ` (${inbox.length})` : ''}`],
              ['memories', `📚 记忆库 (${memories.length})`],
              ['settings', '⚙️ 设置'],
            ] as [Tab, string][]
          ).map(([k, label]) => (
            <button key={k} className={tab === k ? 'active' : ''} onClick={() => setTab(k)}>
              {label}
            </button>
          ))}
        </nav>
        <div className="slogan">
          <div style={{ marginBottom: 8, color: 'var(--text)', fontWeight: 600 }}>本机状态</div>
          <div>已接入工具：{connectedCount} 个</div>
          <div>已沉淀记忆：{memories.length} 条</div>
          <div>覆盖项目：{repoGroups.repos.length} 个</div>
          <div style={{ marginTop: 10 }}>
            <span>一人踩坑，多次复用；跨工具共享记忆。</span>
          </div>
        </div>
      </aside>

      <main className="main">
        {!token && (
          <div className="banner">
            请输入本地访问 Token（运行 <code>memoria console</code> 会自动填入）：
            <div className="row" style={{ marginTop: 8 }}>
              <input value={tokenInput} onChange={(e) => setTokenInput(e.target.value)} placeholder="Bearer Token" />
              <button className="primary" onClick={handleSaveToken}>连接</button>
            </div>
          </div>
        )}
        {error && <div className="banner">{error}</div>}
        {toast && (
          <div className="card" style={{ borderColor: 'var(--green)', display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
            <span>✓ {toast}</span>
            <button className="secondary" onClick={() => setToast(null)}>关闭</button>
          </div>
        )}

        {/* ==================== 1. 工具接入与实时动态 ==================== */}
        {tab === 'tools' && (
          <section>
            <div className="row spread" style={{ marginBottom: 14 }}>
              <div>
                <h2 style={{ marginBottom: 4 }}>工具接入与运行动态</h2>
                <div className="muted">
                  把你电脑上的 AI 编程工具一键接上知微，写代码时自动回忆历史坑点，不同工具共享同一份记忆。
                </div>
              </div>
              <div className="row">
                <button className="secondary" onClick={loadToolsAndActivity}>刷新状态</button>
                <button className="primary" onClick={() => { setTab('inbox'); scanIntoInbox(); }}>✨ 扫描本机历史</button>
              </div>
            </div>

            <div className="grid" style={{ marginBottom: 16 }}>
              {(toolsData?.tools || []).map((t: any) => (
                <div key={t.id} className="card" style={{ borderColor: t.connected ? 'var(--green)' : undefined }}>
                  <div className="row spread" style={{ marginBottom: 6 }}>
                    <strong>{t.name}</strong>
                    {t.connected ? (
                      <span className="pill p-team">✓ 已接入</span>
                    ) : t.installed ? (
                      <span className="pill p-repo">已安装 · 未接入</span>
                    ) : (
                      <span className="muted" style={{ fontSize: 12 }}>未检测到</span>
                    )}
                  </div>
                  <div className="muted" style={{ fontSize: 12.5, marginBottom: 10 }}>{t.mode}</div>
                  <div className="row spread">
                    <span className="muted" style={{ fontSize: 11, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', maxWidth: 170 }} title={t.configPath}>
                      {t.configPath}
                    </span>
                    <button
                      className={t.connected ? 'secondary' : 'primary'}
                      disabled={connectingId === t.id}
                      onClick={() => handleConnectTool(t.id, t.name)}
                    >
                      {connectingId === t.id ? '配置中...' : t.connected ? '重新写入' : '一键接入'}
                    </button>
                  </div>
                </div>
              ))}
            </div>

            <div className="card" style={{ marginBottom: 16 }}>
              <div className="row spread">
                <div>
                  <strong>通用透明代理（适配任意 OpenAI / Anthropic 客户端）</strong>
                  <div className="muted" style={{ marginTop: 4 }}>
                    将工具的 Base URL 指向 <code>{toolsData?.proxyUrl || 'http://127.0.0.1:3721/proxy/v1'}</code>，即可免插件自动注入记忆。
                  </div>
                </div>
                <button
                  className="secondary"
                  onClick={() => {
                    navigator.clipboard.writeText(toolsData?.proxyUrl || 'http://127.0.0.1:3721/proxy/v1');
                    setToast('已复制代理地址');
                  }}
                >
                  复制地址
                </button>
              </div>
            </div>

            <h3 style={{ marginBottom: 10 }}>最近记忆动态</h3>
            <div className="card">
              {(activity?.recentMemories || []).length === 0 ? (
                <div className="muted">
                  还没有记忆动态。点右上角「✨ 扫描本机历史」从你的 OpenCode / Codex / Claude 历史里挑几条经验吧！
                </div>
              ) : (
                <div style={{ display: 'grid', gap: 10 }}>
                  {(activity?.recentMemories || []).map((item: any) => (
                    <div key={item.id} className="row spread" style={{ borderBottom: '1px solid var(--border)', paddingBottom: 8 }}>
                      <div>
                        <span className={`pill ${item.kind === 'reused' ? 'p-team' : 'p-personal'}`}>
                          {item.kind === 'reused' ? `已复用 ${item.hitCount} 次` : '新沉淀'}
                        </span>
                        {item.repoId && <span className="pill p-repo">项目：{item.repoId}</span>}
                        <strong style={{ marginLeft: 4 }}>{item.title}</strong>
                      </div>
                      <span className="muted" style={{ fontSize: 12 }}>
                        {String(item.updatedAt || '').slice(0, 16).replace('T', ' ')}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </section>
        )}

        {/* ==================== 2. 待审收件箱 ==================== */}
        {tab === 'inbox' && (
          <section>
            <div className="row spread" style={{ marginBottom: 14 }}>
              <div>
                <h2 style={{ marginBottom: 4 }}>待审收件箱</h2>
                <div className="muted">
                  从本机历史会话里自动提炼候选经验，先在这里快速把关——有用的点「收录」，废话点「忽略」，绝不污染正式记忆库。
                </div>
              </div>
              <button className="secondary" onClick={() => setShowPasteBox((v) => !v)}>
                {showPasteBox ? '收起粘贴框' : '+ 粘贴一段对话提炼'}
              </button>
            </div>

            <div className="card">
              <div className="row" style={{ flexWrap: 'wrap' }}>
                <select value={scanSource} onChange={(e) => setScanSource(e.target.value)} style={{ maxWidth: 280 }}>
                  <option value="all">扫描全部本机工具（OpenCode / Codex / Claude / CodeAgent / Antigravity）</option>
                  <option value="opencode">仅扫描 OpenCode（opencode.db）</option>
                  <option value="codex">仅扫描 Codex CLI（~/.codex）</option>
                  <option value="claude">仅扫描 Claude Code（~/.claude）</option>
                  <option value="codeagent">仅扫描 CodeAgentCLI（~/.cac）</option>
                  <option value="antigravity">仅扫描 Antigravity</option>
                </select>
                <button className="primary" disabled={scanning} onClick={scanIntoInbox}>
                  {scanning ? '正在扫描分析...' : '✨ 扫描本机历史到收件箱'}
                </button>
                {inbox.length > 0 && (
                  <button className="secondary" onClick={acceptAllInbox}>全部收录 ({inbox.length})</button>
                )}
              </div>
              {scanMeta && (
                <div className="muted" style={{ marginTop: 8, fontSize: 12.5 }}>
                  最近扫描：检查 {scanMeta.scanned} 个会话文件，筛出 {scanMeta.found} 条高信号候选（已自动去重并过滤闲聊）。
                </div>
              )}
            </div>

            {showPasteBox && (
              <div className="card form-box" style={{ borderColor: 'var(--accent)' }}>
                <strong>粘贴一段对话或排障记录，提炼进收件箱</strong>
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
                <button className="primary" onClick={extractPasteToInbox}>提炼到收件箱</button>
              </div>
            )}

            {inbox.length === 0 ? (
              <div className="card" style={{ textAlign: 'center', padding: 36 }}>
                <div style={{ fontSize: 16, marginBottom: 8 }}>收件箱是空的</div>
                <div className="muted" style={{ marginBottom: 14 }}>
                  点击上方「✨ 扫描本机历史到收件箱」，我会从你的 OpenCode / Codex / Claude / CodeAgent 历史里挑出有价值的经验供你确认。
                </div>
                <button className="primary" disabled={scanning} onClick={scanIntoInbox}>
                  {scanning ? '扫描中...' : '立即扫描'}
                </button>
              </div>
            ) : (
              inbox.map((item) => (
                <div key={item.uid} className="card">
                  <div className="row spread" style={{ alignItems: 'flex-start', gap: 12 }}>
                    <div style={{ flex: 1 }}>
                      <div className="row" style={{ gap: 6, marginBottom: 6, flexWrap: 'wrap' }}>
                        <span className="pill p-repo">{item.source}</span>
                        <span className="pill p-personal">{item.repoId ? `项目：${item.repoId}` : '个人通用'}</span>
                        <span className="pill p-team">{TYPE_LABEL[item.memoryType] || item.memoryType}</span>
                      </div>
                      <strong style={{ fontSize: 15 }}>{item.title}</strong>
                    </div>
                    <div className="row" style={{ flexShrink: 0 }}>
                      <button className="primary" onClick={() => acceptInboxItem(item)}>✓ 收入记忆库</button>
                      <button className="secondary" onClick={() => updateInboxItem(item.uid, { editing: !item.editing })}>
                        {item.editing ? '收起修改' : '改两句'}
                      </button>
                      <button className="danger" onClick={() => setInbox((prev) => prev.filter((x) => x.uid !== item.uid))}>✕ 忽略</button>
                    </div>
                  </div>

                  {!item.editing ? (
                    <div style={{ marginTop: 10, display: 'grid', gap: 6, fontSize: 13.5, lineHeight: 1.6 }}>
                      {item.problem && <div><span className="muted">场景/问题：</span>{item.problem}</div>}
                      {item.rootCause && <div><span className="muted">根因：</span>{item.rootCause}</div>}
                      {item.solution && <div><span className="muted">结论/解法：</span>{item.solution}</div>}
                      {item.antiPattern && <div style={{ color: '#f5b87c' }}><span>避坑：</span>{item.antiPattern}</div>}
                    </div>
                  ) : (
                    <div className="form-box" style={{ marginTop: 12 }}>
                      <input value={item.title} onChange={(e) => updateInboxItem(item.uid, { title: e.target.value })} placeholder="标题" />
                      <input value={item.repoId} onChange={(e) => updateInboxItem(item.uid, { repoId: e.target.value })} placeholder="所属项目（留空为通用）" />
                      <textarea value={item.problem} onChange={(e) => updateInboxItem(item.uid, { problem: e.target.value })} placeholder="场景/问题" />
                      <input value={item.rootCause} onChange={(e) => updateInboxItem(item.uid, { rootCause: e.target.value })} placeholder="根因（可选）" />
                      <textarea value={item.solution} onChange={(e) => updateInboxItem(item.uid, { solution: e.target.value })} placeholder="结论/解法" />
                      <button className="primary" onClick={() => acceptInboxItem(item)}>保存并收入记忆库</button>
                    </div>
                  )}
                </div>
              ))
            )}
          </section>
        )}

        {/* ==================== 3. 记忆库 ==================== */}
        {tab === 'memories' && (
          <section>
            <div className="row spread" style={{ marginBottom: 14 }}>
              <div>
                <h2 style={{ marginBottom: 4 }}>我的记忆库</h2>
                <div className="muted">按项目沉淀的工程经验资产，支持随时编辑、一键导出为 Skill 或项目 AGENTS.md。</div>
              </div>
              <div className="row">
                <button className="secondary" onClick={exportAgentsMd}>📄 导出 AGENTS.md</button>
                <button className="primary" onClick={() => setShowCreateForm((v) => !v)}>
                  {showCreateForm ? '收起表单' : '+ 手动记一条'}
                </button>
              </div>
            </div>

            {showCreateForm && (
              <div className="card form-box" style={{ borderColor: 'var(--accent)' }}>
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
                  <button className="primary" onClick={handleCreate}>保存</button>
                  <button className="secondary" onClick={() => setShowCreateForm(false)}>取消</button>
                </div>
              </div>
            )}

            <div className="card" style={{ padding: 12 }}>
              <div className="row" style={{ marginBottom: 10 }}>
                <input
                  value={filterQ}
                  onChange={(e) => setFilterQ(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && loadMemories()}
                  placeholder="搜索记忆关键词..."
                  style={{ flex: 1 }}
                />
                <select value={selectedType} onChange={(e) => setSelectedType(e.target.value)} style={{ width: 120 }}>
                  <option value="ALL">全部类型</option>
                  <option value="TROUBLESHOOTING">排障</option>
                  <option value="EXPERIENCE">经验</option>
                  <option value="CONSTRAINT">规范</option>
                  <option value="PREFERENCE">偏好</option>
                </select>
                <button className="secondary" onClick={loadMemories}>搜索</button>
                {filterQ && <button className="secondary" onClick={() => { setFilterQ(''); setTimeout(loadMemories, 0); }}>清空</button>}
              </div>
              <div className="row" style={{ flexWrap: 'wrap', gap: 6 }}>
                <button className={selectedRepo === 'ALL' ? 'primary' : 'secondary'} onClick={() => setSelectedRepo('ALL')}>全部 ({memories.length})</button>
                {repoGroups.personalCount > 0 && (
                  <button className={selectedRepo === 'PERSONAL' ? 'primary' : 'secondary'} onClick={() => setSelectedRepo('PERSONAL')}>
                    个人通用 ({repoGroups.personalCount})
                  </button>
                )}
                {repoGroups.repos.map(([repo, count]) => (
                  <button key={repo} className={selectedRepo === repo ? 'primary' : 'secondary'} onClick={() => setSelectedRepo(repo)}>
                    项目：{repo} ({count})
                  </button>
                ))}
              </div>
            </div>

            {exportPreview && (
              <div className="card" style={{ borderColor: 'var(--orange)' }}>
                <div className="row spread">
                  <strong>{exportPreview.title}</strong>
                  <div className="row">
                    <button className="secondary" onClick={() => { navigator.clipboard.writeText(exportPreview.markdown); setToast('已复制到剪贴板'); }}>复制</button>
                    <button className="primary" onClick={() => {
                      const blob = new Blob([exportPreview.markdown], { type: 'text/markdown' });
                      const a = document.createElement('a');
                      a.href = URL.createObjectURL(blob);
                      a.download = exportPreview.filename;
                      a.click();
                    }}>下载 {exportPreview.filename}</button>
                    <button className="secondary" onClick={() => setExportPreview(null)}>关闭</button>
                  </div>
                </div>
                <pre style={{ marginTop: 10 }}>{exportPreview.markdown}</pre>
              </div>
            )}

            {visibleMemories.map((m) => (
              <div key={m.id} className="card mem-item">
                <div className="row spread" style={{ alignItems: 'flex-start', gap: 12 }}>
                  <div style={{ flex: 1 }}>
                    <div className="row" style={{ gap: 6, marginBottom: 6, flexWrap: 'wrap' }}>
                      <span className={`pill ${m.scope?.repoId ? 'p-repo' : 'p-personal'}`}>
                        {m.scope?.repoId ? `项目：${m.scope.repoId}` : '个人通用'}
                      </span>
                      <span className="pill p-team">{TYPE_LABEL[m.memoryType] || m.memoryType}</span>
                      <span className="muted" style={{ fontSize: 12 }}>
                        {TRUST_LABEL[m.trust] || m.trust} · v{m.version} · 已复用 {m.hitCount} 次
                      </span>
                      {m.state === 'QUARANTINED' && (
                        <span className="pill" style={{ background: 'rgba(235,87,87,.2)', color: '#f59b9b' }}>已暂停注入</span>
                      )}
                    </div>
                    <div style={{ fontSize: 15, fontWeight: 600 }}>{m.title}</div>
                  </div>
                  <div className="row" style={{ flexShrink: 0 }}>
                    <button className="secondary" onClick={() => handleFeedback(m.id, true)}>👍 {m.positiveFeedback || 0}</button>
                    <button className="secondary" onClick={() => handleFeedback(m.id, false)}>👎 {m.negativeFeedback || 0}</button>
                    {m.state === 'QUARANTINED' && <button className="primary" onClick={() => handleRestore(m.id)}>恢复</button>}
                    <button className="secondary" onClick={() => openDetail(m.id)}>{expandedId === m.id ? '收起' : '详情/编辑'}</button>
                    <button className="secondary" onClick={() => generateSkill(m.id)}>导出 Skill</button>
                    <button className="danger" onClick={() => handleDelete(m.id)}>删除</button>
                  </div>
                </div>

                <div style={{ marginTop: 10, display: 'grid', gap: 6, fontSize: 13.5, lineHeight: 1.6 }}>
                  {m.problem && <div><span className="muted">场景/问题：</span>{m.problem}</div>}
                  {m.rootCause && <div><span className="muted">根因：</span>{m.rootCause}</div>}
                  {m.solution && <div><span className="muted">结论/解法：</span>{m.solution}</div>}
                  {m.antiPattern && <div style={{ color: '#f5b87c' }}><span>避坑：</span>{m.antiPattern}</div>}
                </div>

                {expandedId === m.id && detailData && (
                  <div style={{ marginTop: 14, paddingTop: 14, borderTop: '1px solid var(--border)' }}>
                    <div className="form-box">
                      <input value={editTitle} onChange={(e) => setEditTitle(e.target.value)} placeholder="标题" />
                      <textarea value={editProblem} onChange={(e) => setEditProblem(e.target.value)} placeholder="场景 / 问题" />
                      <input value={editRootCause} onChange={(e) => setEditRootCause(e.target.value)} placeholder="根因（可选）" />
                      <textarea value={editSolution} onChange={(e) => setEditSolution(e.target.value)} placeholder="结论 / 解法" />
                      <input value={editAnti} onChange={(e) => setEditAnti(e.target.value)} placeholder="避坑提醒（可选）" />
                      <div className="row">
                        <button className="primary" onClick={() => saveEdit(m.id)}>保存修改</button>
                        <button
                          className="secondary"
                          onClick={() => {
                            setPromId(m.id);
                            setPromTarget(m.scope?.repoId ? 'L2-Repo' : 'L2-Team');
                            setSettingsSub('share');
                            setTab('settings');
                          }}
                        >
                          分享给团队 →
                        </button>
                      </div>
                    </div>

                    <div style={{ marginTop: 12 }}>
                      <div className="muted" style={{ marginBottom: 6 }}>补充验证来源（CI / PR / Review / 缺陷单）</div>
                      <div className="row">
                        <select value={evType} onChange={(e) => setEvType(e.target.value)} style={{ width: 110 }}>
                          <option value="CI">CI</option>
                          <option value="PR">PR</option>
                          <option value="REVIEW">Review</option>
                          <option value="DTS">缺陷单</option>
                          <option value="ADR">架构决策</option>
                        </select>
                        <input value={evSourceId} onChange={(e) => setEvSourceId(e.target.value)} placeholder="编号（如 PR-128）" style={{ width: 180 }} />
                        <input value={evSummary} onChange={(e) => setEvSummary(e.target.value)} placeholder="说明" style={{ flex: 1 }} />
                        <button className="secondary" onClick={() => submitEvidence(m.id)}>添加</button>
                      </div>
                    </div>

                    <div className="form-grid" style={{ marginTop: 12 }}>
                      <div className="card" style={{ marginBottom: 0 }}>
                        <strong style={{ fontSize: 13 }}>验证记录 ({detailData.evidence?.length || 0})</strong>
                        {(detailData.evidence || []).length === 0 ? (
                          <div className="muted" style={{ marginTop: 6 }}>暂无验证记录</div>
                        ) : (
                          (detailData.evidence || []).map((ev: any) => (
                            <div key={ev.id} style={{ fontSize: 12.5, marginTop: 6 }}>
                              <span className="pill p-team">{ev.sourceType}</span> <b>{ev.sourceId}</b> {ev.summary}
                            </div>
                          ))
                        )}
                      </div>
                      <div className="card" style={{ marginBottom: 0 }}>
                        <strong style={{ fontSize: 13 }}>版本历史 ({detailData.versions?.length || 0})</strong>
                        {(detailData.versions || []).length === 0 ? (
                          <div className="muted" style={{ marginTop: 6 }}>当前为 v{m.version}</div>
                        ) : (
                          (detailData.versions || []).map((v: any, idx: number) => (
                            <div key={idx} style={{ fontSize: 12.5, marginTop: 6 }}>
                              <span className="pill p-personal">v{v.version}</span> {v.body?.title || m.title}
                            </div>
                          ))
                        )}
                      </div>
                    </div>
                  </div>
                )}
              </div>
            ))}
          </section>
        )}

        {/* ==================== 4. 设置 ==================== */}
        {tab === 'settings' && (
          <section>
            <h2 style={{ marginBottom: 12 }}>设置</h2>
            <div className="row" style={{ marginBottom: 14, flexWrap: 'wrap' }}>
              <button className={settingsSub === 'llm' ? 'primary' : 'secondary'} onClick={() => setSettingsSub('llm')}>精炼大模型</button>
              <button className={settingsSub === 'model' ? 'primary' : 'secondary'} onClick={() => setSettingsSub('model')}>语义搜索模型</button>
              <button className={settingsSub === 'share' ? 'primary' : 'secondary'} onClick={() => setSettingsSub('share')}>分享给团队</button>
              <button className={settingsSub === 'privacy' ? 'primary' : 'secondary'} onClick={() => setSettingsSub('privacy')}>备份与诊断</button>
            </div>

            {settingsSub === 'llm' && (
              <div className="card form-box">
                <strong>配置精炼大模型（强烈推荐，大幅提升记忆提炼质量）</strong>
                <div className="muted">
                  未配置时使用纯本地规则提炼；接入本机 Ollama 或任意 OpenAI 兼容模型（DeepSeek / Qwen / GPT 等）后，会自动把长会话精炼成极简高质量卡片。
                </div>
                <div className="form-grid">
                  <div>
                    <div className="muted" style={{ marginBottom: 4 }}>是否启用大模型精炼</div>
                    <select value={llmEnabled ? 'on' : 'off'} onChange={(e) => setLlmEnabled(e.target.value === 'on')}>
                      <option value="off">关闭（仅用本地离线规则）</option>
                      <option value="on">开启（大模型精炼，失败自动回退规则）</option>
                    </select>
                  </div>
                  <div>
                    <div className="muted" style={{ marginBottom: 4 }}>模型名称</div>
                    <input value={llmModel} onChange={(e) => setLlmModel(e.target.value)} placeholder="如：qwen2.5-coder:7b / deepseek-chat / gpt-4o-mini" />
                  </div>
                  <div>
                    <div className="muted" style={{ marginBottom: 4 }}>接口地址（OpenAI 兼容 /v1）</div>
                    <input value={llmBaseUrl} onChange={(e) => setLlmBaseUrl(e.target.value)} placeholder="http://127.0.0.1:11434/v1" />
                  </div>
                  <div>
                    <div className="muted" style={{ marginBottom: 4 }}>API Key（本机 Ollama 可留空）{llmHasKey ? ' · 已保存' : ''}</div>
                    <input type="password" value={llmApiKey} onChange={(e) => setLlmApiKey(e.target.value)} placeholder={llmHasKey ? '已保存（留空保持不变）' : 'sk-...'} />
                  </div>
                </div>
                <button className="primary" onClick={saveLlmConfig}>保存大模型配置</button>
              </div>
            )}

            {settingsSub === 'model' && (
              <div className="card form-box">
                <div className="muted">控制记忆检索时使用的本地向量模型（默认零依赖离线可用）。</div>
                <div className="form-grid">
                  <div>
                    <div className="muted" style={{ marginBottom: 4 }}>向量模型来源</div>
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
                    <div className="muted" style={{ marginBottom: 4 }}>语义搜索</div>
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
                  <button className="primary" onClick={saveEmbeddingConfig}>保存设置</button>
                  <button className="secondary" onClick={async () => setEmbTestResult(await api('/embedding/test', { method: 'POST', body: JSON.stringify({}) }))}>测试速度</button>
                  <button className="secondary" onClick={async () => {
                    const r = await api<any>('/index/rebuild', { method: 'POST' });
                    setToast(`已重建 ${r.rebuilt} 条记忆的向量索引`);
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
                <div className="muted">把你验证过的经验自动脱敏（移除密钥/邮箱/内网 IP）后分享到团队或仓库共享池。</div>
                <div className="row">
                  <input value={promId} onChange={(e) => setPromId(e.target.value)} placeholder="记忆 ID（可从记忆库“详情/编辑→分享给团队”自动带入）" style={{ flex: 1 }} />
                  <select value={promTarget} onChange={(e) => setPromTarget(e.target.value as any)} style={{ width: 150 }}>
                    <option value="L2-Repo">仓库共享池</option>
                    <option value="L2-Team">团队共享池</option>
                  </select>
                  <button className="secondary" onClick={async () => setPromPreview(await api('/promotions/preview', { method: 'POST', body: JSON.stringify({ memoryId: promId.trim(), targetPool: promTarget }) }))}>脱敏检查</button>
                  <button className="primary" onClick={async () => {
                    await api('/promotions', { method: 'POST', body: JSON.stringify({ memoryId: promId.trim(), targetPool: promTarget }) });
                    setToast('已提交分享');
                    loadPromotions();
                  }}>确认分享</button>
                </div>
                {promPreview && (
                  <div className="card" style={{ marginTop: 8 }}>
                    <div>{promPreview.report?.eligible ? '✓ 满足分享条件' : '✗ 尚不满足分享条件'}</div>
                    {(promPreview.report?.reasons || []).map((r: string, i: number) => (
                      <div key={i} className="muted">• {r}</div>
                    ))}
                  </div>
                )}
                {promotions.length > 0 && <div className="muted">历史分享记录：{promotions.length} 条</div>}
              </div>
            )}

            {settingsSub === 'privacy' && (
              <div style={{ display: 'grid', gap: 14 }}>
                <div className="card form-box">
                  <strong>数据备份与清理</strong>
                  <div className="muted">所有记忆默认仅存于本机 SQLite（{dashboard ? `${(dashboard.stats.dbSizeBytes / 1024).toFixed(1)} KB` : '-'}），不会自动上传。</div>
                  <div className="row">
                    <button className="primary" onClick={async () => {
                      const data = await api('/privacy/export');
                      const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
                      const a = document.createElement('a');
                      a.href = URL.createObjectURL(blob);
                      a.download = 'memoria-export.json';
                      a.click();
                    }}>导出全部记忆 (JSON)</button>
                    <button className="danger" onClick={async () => {
                      const r = await api<any>('/privacy/purge-events', { method: 'POST', body: JSON.stringify({ olderThanDays: 30 }) });
                      setToast(`已清理 ${r.deleted} 条 30 天前的临时日志`);
                    }}>清理 30 天前临时日志</button>
                  </div>
                </div>

                <div className="card">
                  <div className="row spread">
                    <div>
                      <strong>高级：检索命中诊断（开发者排错用）</strong>
                      <div className="muted">仅在怀疑某条记忆为什么没自动注入时使用</div>
                    </div>
                    <button className="secondary" onClick={() => setShowDiag((v) => !v)}>{showDiag ? '收起' : '展开诊断'}</button>
                  </div>
                  {showDiag && (
                    <div className="form-box" style={{ marginTop: 12 }}>
                      <div className="row">
                        <input value={diagQuery} onChange={(e) => setDiagQuery(e.target.value)} placeholder="输入测试问题..." style={{ flex: 1 }} />
                        <select value={diagRepo} onChange={(e) => setDiagRepo(e.target.value)} style={{ width: 180 }}>
                          <option value="">不限定项目</option>
                          {repoGroups.repos.map(([repo]) => <option key={repo} value={repo}>{repo}</option>)}
                        </select>
                        <button className="primary" onClick={runDiagSearch}>诊断</button>
                      </div>
                      {diagResult && (
                        <div style={{ fontSize: 13 }}>
                          <div className="muted">耗时 {diagResult.latencyMs?.toFixed(1)}ms · 命中 {diagResult.items?.length || 0} 条 · 过滤 {diagResult.filtered?.length || 0} 条</div>
                          {(diagResult.filtered || []).map((f: any, idx: number) => (
                            <div key={idx} className="muted" style={{ marginTop: 4 }}>[{f.stage}] {f.title} — {f.reason}</div>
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
  );
}

function splitCsv(s: string): string[] {
  return s.split(',').map((x) => x.trim()).filter(Boolean);
}
