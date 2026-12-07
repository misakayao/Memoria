import { useEffect, useState } from 'react';
import { api, bootstrapToken, DashboardPayload, MemoryUnit, setStoredToken } from './api';

type Tab = 'dashboard' | 'memories' | 'sessions' | 'lab' | 'promote' | 'embedding' | 'privacy';

const splitCsv = (v: string) => v.split(',').map((s) => s.trim()).filter(Boolean);

export default function App() {
  const [token, setToken] = useState<string>(() => bootstrapToken());
  const [tokenInput, setTokenInput] = useState('');
  const [tab, setTab] = useState<Tab>('dashboard');
  const [dashboard, setDashboard] = useState<DashboardPayload | null>(null);
  const [memories, setMemories] = useState<MemoryUnit[]>([]);
  const [filterQ, setFilterQ] = useState('');
  const [filterPool, setFilterPool] = useState('');
  const [error, setError] = useState<string | null>(null);

  // Create form
  const [pool, setPool] = useState<'L1-Personal' | 'L1-Repo'>('L1-Personal');
  const [memoryType, setMemoryType] = useState('EXPERIENCE');
  const [title, setTitle] = useState('');
  const [repoId, setRepoId] = useState('');
  const [problem, setProblem] = useState('');
  const [solution, setSolution] = useState('');
  const [errorCodes, setErrorCodes] = useState('');
  const [techStack, setTechStack] = useState('');

  // Sessions retro-distill
  const [sessions, setSessions] = useState<any[]>([]);
  const [retroContent, setRetroContent] = useState('');
  const [retroRepo, setRetroRepo] = useState('');
  const [retroName, setRetroName] = useState('');
  const [retroResult, setRetroResult] = useState<any>(null);
  const [scanResult, setScanResult] = useState<any>(null);

  // Memory detail / edit / evidence / skill drawer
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
  const [skillPreview, setSkillPreview] = useState<any>(null);
  const [toast, setToast] = useState<string | null>(null);

  // Retrieval Lab
  const [labQuery, setLabQuery] = useState('');
  const [labRepo, setLabRepo] = useState('');
  const [labFile, setLabFile] = useState('');
  const [labTech, setLabTech] = useState('');
  const [labResult, setLabResult] = useState<any>(null);

  // Promote
  const [promId, setPromId] = useState('');
  const [promTarget, setPromTarget] = useState<'L2-Repo' | 'L2-Team'>('L2-Repo');
  const [promPreview, setPromPreview] = useState<any>(null);
  const [promotions, setPromotions] = useState<any[]>([]);

  // Embedding
  const [embStatus, setEmbStatus] = useState<any>(null);
  const [embProvider, setEmbProvider] = useState('builtin');
  const [embEnabled, setEmbEnabled] = useState(true);
  const [embBaseUrl, setEmbBaseUrl] = useState('http://127.0.0.1:11434/v1');
  const [embModel, setEmbModel] = useState('bge-small-zh-v1.5');
  const [embModelDir, setEmbModelDir] = useState('./models/bge-small-zh-v1.5');
  const [embDim, setEmbDim] = useState(256);
  const [embIdle, setEmbIdle] = useState(600);
  const [embTestResult, setEmbTestResult] = useState<any>(null);
  const [embMsg, setEmbMsg] = useState<string | null>(null);

  const loadDashboard = async () => {
    try {
      setError(null);
      setDashboard(await api<DashboardPayload>('/dashboard'));
    } catch (e: any) {
      setError(e.message);
    }
  };

  const loadMemories = async () => {
    try {
      setError(null);
      const q = encodeURIComponent(filterQ);
      const p = encodeURIComponent(filterPool);
      setMemories(await api<MemoryUnit[]>(`/memories?q=${q}&pool=${p}`));
    } catch (e: any) {
      setError(e.message);
    }
  };

  const loadPromotions = async () => {
    try {
      setPromotions(await api<any[]>('/promotions'));
    } catch (e: any) {
      setError(e.message);
    }
  };

  const loadEmbedding = async () => {
    try {
      const s = await api<any>('/embedding/status');
      setEmbStatus(s);
      const cfg = s?.worker?.config;
      if (cfg) {
        setEmbProvider(cfg.provider || 'builtin');
        setEmbEnabled(cfg.enabled !== false);
        if (cfg.baseUrl) setEmbBaseUrl(cfg.baseUrl);
        if (cfg.model) setEmbModel(cfg.model);
        if (cfg.modelDir) setEmbModelDir(cfg.modelDir);
        if (cfg.dimension) setEmbDim(cfg.dimension);
        if (cfg.idleUnloadSecs) setEmbIdle(cfg.idleUnloadSecs);
      }
    } catch (e: any) {
      setError(e.message);
    }
  };

  const saveEmbeddingConfig = async () => {
    try {
      setError(null);
      setEmbMsg(null);
      await api('/embedding/config', {
        method: 'PATCH',
        body: JSON.stringify({
          provider: embProvider,
          enabled: embEnabled,
          baseUrl: embProvider === 'local-http' ? embBaseUrl : null,
          model: embProvider === 'builtin' ? null : embModel,
          modelDir: embProvider === 'onnx' ? embModelDir : null,
          dimension: Number(embDim) || 256,
          idleUnloadSecs: Number(embIdle) || 600,
        }),
      });
      setEmbMsg('配置已保存并热生效（已持久化到本地 SQLite，切换模型后建议点击“重建向量索引”）。');
      await loadEmbedding();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const testEmbedding = async () => {
    try {
      setError(null);
      setEmbTestResult(await api('/embedding/test', { method: 'POST', body: JSON.stringify({}) }));
      await loadEmbedding();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const loadSessions = async () => {
    try {
      setSessions(await api<any[]>('/sessions'));
    } catch (e: any) {
      setError(e.message);
    }
  };

  const runRetroImport = async (commit: boolean) => {
    try {
      setError(null);
      const res = await api<any>('/sessions/import', {
        method: 'POST',
        body: JSON.stringify({
          content: retroContent,
          repoId: retroRepo || null,
          sessionName: retroName || null,
          commit,
        }),
      });
      setRetroResult(res);
      if (commit) {
        await loadSessions();
        await loadMemories();
      }
    } catch (e: any) {
      setError(e.message);
    }
  };

  const distillRecordedSession = async (sid: string, commit: boolean) => {
    try {
      setError(null);
      const res = await api<any>(`/sessions/${encodeURIComponent(sid)}/distill`, {
        method: 'POST',
        body: JSON.stringify({ commit }),
      });
      setRetroResult(res);
      if (commit) {
        await loadSessions();
        await loadMemories();
      }
    } catch (e: any) {
      setError(e.message);
    }
  };

  useEffect(() => {
    if (!token) return;
    if (tab === 'dashboard') loadDashboard();
    if (tab === 'memories') loadMemories();
    if (tab === 'sessions') loadSessions();
    if (tab === 'promote') loadPromotions();
    if (tab === 'embedding') loadEmbedding();
  }, [tab, token]);

  const handleSaveToken = () => {
    setStoredToken(tokenInput);
    setToken(tokenInput.trim());
  };

  const handleCreate = async () => {
    try {
      setError(null);
      await api('/memories', {
        method: 'POST',
        body: JSON.stringify({
          pool,
          memoryType,
          title,
          repoId: repoId || null,
          problem,
          solution,
          errorCodes: splitCsv(errorCodes),
          techStack: splitCsv(techStack),
        }),
      });
      setTitle('');
      setProblem('');
      setSolution('');
      await loadMemories();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const handleDelete = async (id: string) => {
    await api(`/memories/${id}`, { method: 'DELETE' });
    await loadMemories();
  };

  const handleFeedback = async (id: string, positive: boolean) => {
    const res = await api<any>(`/memories/${id}/feedback`, {
      method: 'POST',
      body: JSON.stringify({ positive }),
    });
    if (res.autoQuarantined) {
      setError(`记忆 ${id.slice(0, 8)} 连续负反馈达到熔断阈值，已自动隔离（QUARANTINED）！`);
    }
    await loadMemories();
  };

  const handleRestore = async (id: string) => {
    await api(`/memories/${id}`, {
      method: 'PATCH',
      body: JSON.stringify({ state: 'ACTIVE' }),
    });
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
      setToast('已保存修改，版本号递增并重新计算向量！');
      const d = await api<any>(`/memories/${id}`);
      setDetailData(d);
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
        body: JSON.stringify({
          sourceType: evType,
          sourceId: evSourceId.trim(),
          summary: evSummary.trim() || null,
          verificationStatus: 'PASS',
        }),
      });
      setEvSourceId('');
      setEvSummary('');
      setToast('工程证据已添加！');
      const d = await api<any>(`/memories/${id}`);
      setDetailData(d);
      await loadMemories();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const generateSkill = async (id: string) => {
    try {
      setError(null);
      const sk = await api<any>(`/memories/${id}/synthesize-skill`, { method: 'POST' });
      setSkillPreview(sk);
    } catch (e: any) {
      setError(e.message);
    }
  };

  const seedDemo = async () => {
    try {
      setError(null);
      const r = await api<any>('/demo/seed', { method: 'POST' });
      setToast(`已写入 ${r.created} 条示例工程记忆（含 CI 证据），现在可以去「我的记忆」或「检索实验室」体验！`);
      await loadDashboard();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const scanLocalSessions = async (commit: boolean) => {
    try {
      setError(null);
      const r = await api<any>('/sessions/scan-local', {
        method: 'POST',
        body: JSON.stringify({ source: 'all', repoId: retroRepo || null, commit }),
      });
      setScanResult(r);
      if (commit) {
        setToast(`已扫描 ${r.scannedFiles} 个本地会话，新入库 ${r.createdCount} 条记忆！`);
        await loadSessions();
        await loadMemories();
      }
    } catch (e: any) {
      setError(e.message);
    }
  };

  const handleExplain = async () => {
    try {
      setError(null);
      setLabResult(
        await api('/search/explain', {
          method: 'POST',
          body: JSON.stringify({
            query: labQuery,
            repoId: labRepo || null,
            filePath: labFile || null,
            techStack: splitCsv(labTech),
          }),
        }),
      );
    } catch (e: any) {
      setError(e.message);
    }
  };

  const handlePreviewPromote = async () => {
    try {
      setError(null);
      setPromPreview(
        await api('/promotions/preview', {
          method: 'POST',
          body: JSON.stringify({ memoryId: promId.trim(), targetPool: promTarget }),
        }),
      );
    } catch (e: any) {
      setError(e.message);
    }
  };

  const handleSubmitPromote = async () => {
    try {
      setError(null);
      await api('/promotions', {
        method: 'POST',
        body: JSON.stringify({ memoryId: promId.trim(), targetPool: promTarget }),
      });
      await loadPromotions();
    } catch (e: any) {
      setError(e.message);
    }
  };

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <h1>知微 · Memoria</h1>
          <p>AI Engineering Memory System</p>
        </div>
        <nav>
          {(
            [
              ['dashboard', 'Dashboard 总览'],
              ['memories', '我的记忆 (L1)'],
              ['sessions', '会话提炼 (Sessions)'],
              ['lab', '检索实验室'],
              ['promote', '知识晋升'],
              ['embedding', 'Embedding 与索引'],
              ['privacy', '数据与隐私'],
            ] as [Tab, string][]
          ).map(([k, label]) => (
            <button key={k} className={tab === k ? 'active' : ''} onClick={() => setTab(k)}>
              {label}
            </button>
          ))}
        </nav>
        <div className="slogan">
          让经验沉淀，让知识流动，让智能进化。
          <br />
          <span>一人踩坑，多人免疫；一次积累，持续复用。</span>
        </div>
      </aside>

      <main className="main">
        {!token && (
          <div className="banner">
            请通过 <code>memoria console</code> 打开，或粘贴 <code>daemon.json</code> 中的 Token：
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

        {tab === 'dashboard' && dashboard && (
          <section>
            <h2>个人记忆中心 · Dashboard</h2>
            <div className="spectrum">
              <div className="card c-personal">
                <span className="pill p-personal">Personal Memory</span>
                <div className="muted">L1-Personal · 个人记忆</div>
                <div className="kpi">{dashboard.stats.l1PersonalCount}</div>
              </div>
              <div className="card c-repo">
                <span className="pill p-repo">Repository Memory</span>
                <div className="muted">L1-Repo · 仓库记忆</div>
                <div className="kpi">{dashboard.stats.l1RepoCount}</div>
              </div>
              <div className="card c-team">
                <span className="pill p-team">Team Knowledge</span>
                <div className="muted">L2-Team · 团队知识</div>
                <div className="kpi muted-sm">Phase 2</div>
              </div>
              <div className="card c-org">
                <span className="pill p-org">Organization Wisdom</span>
                <div className="muted">L3-Org · 组织智慧</div>
                <div className="kpi muted-sm">Phase 3</div>
              </div>
            </div>
            <div className="grid">
              <div className="card"><div className="muted">本周新增记忆</div><div className="kpi">{dashboard.stats.newThisWeek}</div></div>
              <div className="card"><div className="muted">本周检索命中</div><div className="kpi">{dashboard.stats.hitsThisWeek}</div></div>
              <div className="card"><div className="muted">待晋升知识</div><div className="kpi">{dashboard.stats.pendingPromotions}</div></div>
              <div className="card"><div className="muted">本地 L0 事件</div><div className="kpi">{dashboard.stats.l0EventsCount}</div></div>
              <div className="card"><div className="muted">向量索引数</div><div className="kpi">{dashboard.stats.vectorCount}</div></div>
              <div className="card"><div className="muted">数据库占用</div><div className="kpi">{(dashboard.stats.dbSizeBytes / 1024).toFixed(1)} KB</div></div>
            </div>
            <div className="card" style={{ marginTop: 14 }}>
              <div className="row spread">
                <div>
                  <strong>快速开始与快捷接入</strong>
                  <div className="muted" style={{ marginTop: 4 }}>
                    多 CLI 一键接入（TUI 多选）：<code>memoria init</code> · 本地体检：<code>memoria doctor</code> · 透明代理：<code>http://127.0.0.1:3721/proxy/v1</code>
                  </div>
                </div>
                <div className="row">
                  <button className="primary" onClick={seedDemo}>一键写入 3 条示例记忆</button>
                  <button className="secondary" onClick={() => setTab('sessions')}>扫描历史会话</button>
                </div>
              </div>
            </div>
          </section>
        )}

        {tab === 'memories' && (
          <section>
            <h2>我的记忆（Personal Memory / Repository Memory）</h2>
            <div className="card form-box">
              <div className="form-grid">
                <select value={pool} onChange={(e) => setPool(e.target.value as any)}>
                  <option value="L1-Personal">L1-Personal（个人记忆）</option>
                  <option value="L1-Repo">L1-Repo（仓库记忆）</option>
                </select>
                <select value={memoryType} onChange={(e) => setMemoryType(e.target.value)}>
                  <option value="EXPERIENCE">EXPERIENCE</option>
                  <option value="TROUBLESHOOTING">TROUBLESHOOTING</option>
                  <option value="PREFERENCE">PREFERENCE（永不晋升）</option>
                  <option value="CONSTRAINT">CONSTRAINT</option>
                  <option value="CONVENTION">CONVENTION</option>
                </select>
                <input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="标题" />
                <input value={repoId} onChange={(e) => setRepoId(e.target.value)} placeholder="仓库标识（L1-Repo 必填）" />
                <input value={errorCodes} onChange={(e) => setErrorCodes(e.target.value)} placeholder="错误码（逗号分隔）" />
                <input value={techStack} onChange={(e) => setTechStack(e.target.value)} placeholder="技术栈（逗号分隔）" />
              </div>
              <textarea value={problem} onChange={(e) => setProblem(e.target.value)} placeholder="问题描述" />
              <textarea value={solution} onChange={(e) => setSolution(e.target.value)} placeholder="解决方案" />
              <button className="primary" onClick={handleCreate}>保存记忆</button>
            </div>
            <div className="row" style={{ marginBottom: 12 }}>
              <input value={filterQ} onChange={(e) => setFilterQ(e.target.value)} placeholder="搜索记忆..." style={{ maxWidth: 280 }} />
              <select value={filterPool} onChange={(e) => setFilterPool(e.target.value)} style={{ maxWidth: 180 }}>
                <option value="">全部池</option>
                <option value="L1-Personal">L1-Personal</option>
                <option value="L1-Repo">L1-Repo</option>
              </select>
              <button className="secondary" onClick={loadMemories}>查询</button>
            </div>
            {memories.map((m) => (
              <div key={m.id} className="card mem-item">
                <div className="row spread">
                  <div>
                    <span className={`pill ${m.pool === 'L1-Personal' ? 'p-personal' : 'p-repo'}`}>{m.pool}</span>
                    <span className="pill p-team">{m.priority} · {m.trust}</span>
                    {m.state === 'QUARANTINED' && <span className="pill" style={{ background: 'rgba(235,87,87,.2)', color: '#f59b9b' }}>已自动熔断隔离</span>}
                    <strong>{m.title}</strong>
                  </div>
                  <div className="row">
                    <button className="secondary" onClick={() => handleFeedback(m.id, true)}>👍 {m.positiveFeedback || 0}</button>
                    <button className="secondary" onClick={() => handleFeedback(m.id, false)}>👎 {m.negativeFeedback || 0}</button>
                    {m.state === 'QUARANTINED' && <button className="primary" onClick={() => handleRestore(m.id)}>恢复激活</button>}
                    <button className="secondary" onClick={() => openDetail(m.id)}>{expandedId === m.id ? '收起' : '详情/编辑'}</button>
                    <button className="secondary" onClick={() => generateSkill(m.id)}>生成 Skill</button>
                    <button className="secondary" onClick={() => { setPromId(m.id); setPromTarget(m.pool === 'L1-Personal' ? 'L2-Team' : 'L2-Repo'); setTab('promote'); }}>晋升</button>
                    <button className="danger" onClick={() => handleDelete(m.id)}>删除</button>
                  </div>
                </div>
                <div className="muted">ID: {m.id} · v{m.version} · 命中 {m.hitCount} · {m.scope.repoId || '跨仓'}</div>
                {m.problem && <p><b>问题：</b>{m.problem}</p>}
                {m.solution && <p><b>解法：</b>{m.solution}</p>}

                {expandedId === m.id && detailData && (
                  <div style={{ marginTop: 12, paddingTop: 12, borderTop: '1px solid var(--border)' }}>
                    <div className="form-box">
                      <div className="muted">在线编辑（保存后自动递增版本并重算向量）</div>
                      <input value={editTitle} onChange={(e) => setEditTitle(e.target.value)} placeholder="标题" />
                      <textarea value={editProblem} onChange={(e) => setEditProblem(e.target.value)} placeholder="问题描述" />
                      <input value={editRootCause} onChange={(e) => setEditRootCause(e.target.value)} placeholder="根因（可选）" />
                      <textarea value={editSolution} onChange={(e) => setEditSolution(e.target.value)} placeholder="解决方案" />
                      <input value={editAnti} onChange={(e) => setEditAnti(e.target.value)} placeholder="反模式 / 避坑提醒（可选）" />
                      <button className="primary" onClick={() => saveEdit(m.id)}>保存修改</button>
                    </div>

                    <div style={{ marginTop: 14 }}>
                      <div className="muted" style={{ marginBottom: 6 }}>补充工程验证证据（CI / PR / Review / DTS / ADR）</div>
                      <div className="row">
                        <select value={evType} onChange={(e) => setEvType(e.target.value)} style={{ width: 120 }}>
                          <option value="CI">CI</option>
                          <option value="PR">PR</option>
                          <option value="REVIEW">REVIEW</option>
                          <option value="DTS">DTS</option>
                          <option value="ADR">ADR</option>
                        </select>
                        <input value={evSourceId} onChange={(e) => setEvSourceId(e.target.value)} placeholder="来源编号（如 PR-128 / CI-9901）" style={{ width: 220 }} />
                        <input value={evSummary} onChange={(e) => setEvSummary(e.target.value)} placeholder="验证说明（可选）" style={{ flex: 1 }} />
                        <button className="secondary" onClick={() => submitEvidence(m.id)}>添加证据</button>
                      </div>
                    </div>

                    <div className="form-grid" style={{ marginTop: 14 }}>
                      <div>
                        <div className="muted">证据记录 ({detailData.evidence?.length || 0})</div>
                        <pre>{JSON.stringify(detailData.evidence || [], null, 2)}</pre>
                      </div>
                      <div>
                        <div className="muted">版本历史 ({detailData.versions?.length || 0})</div>
                        <pre>{JSON.stringify((detailData.versions || []).map((v: any) => ({ version: v.version, changedAt: v.changedAt, title: v.body?.title })), null, 2)}</pre>
                      </div>
                    </div>
                  </div>
                )}
              </div>
            ))}
            {skillPreview && (
              <div className="card" style={{ borderColor: 'var(--orange)' }}>
                <div className="row spread">
                  <strong>已合成可执行 Skill：{skillPreview.slug}</strong>
                  <div className="row">
                    <button className="secondary" onClick={() => { navigator.clipboard.writeText(skillPreview.markdown); setToast('已复制 SKILL.md 到剪贴板！'); }}>复制 SKILL.md</button>
                    <button className="primary" onClick={() => {
                      const blob = new Blob([skillPreview.markdown], { type: 'text/markdown' });
                      const a = document.createElement('a');
                      a.href = URL.createObjectURL(blob);
                      a.download = 'SKILL.md';
                      a.click();
                    }}>下载 SKILL.md</button>
                    <button className="secondary" onClick={() => setSkillPreview(null)}>关闭</button>
                  </div>
                </div>
                <pre style={{ marginTop: 10 }}>{skillPreview.markdown}</pre>
              </div>
            )}
          </section>
        )}

        {tab === 'sessions' && (
          <section>
            <h2>历史会话提炼（Retro-Distillation）</h2>
            <p className="muted">粘贴任意历史 AI Coding 对话、排障日志或 Claude Code JSONL，一键提炼为结构化 L1 记忆；也可直接对本地已采集的 L0 会话重新提炼。</p>
            <div className="card form-box">
              <div className="form-grid">
                <input value={retroName} onChange={(e) => setRetroName(e.target.value)} placeholder="会话名称（可选，如 fix-hikari-timeout）" />
                <input value={retroRepo} onChange={(e) => setRetroRepo(e.target.value)} placeholder="关联仓库标识（可选，不填则沉淀为 L1-Personal）" />
              </div>
              <textarea
                value={retroContent}
                onChange={(e) => setRetroContent(e.target.value)}
                placeholder={'粘贴历史对话 / 排障记录 / Claude Code .jsonl 内容...\n例：\nUser: 运行 cargo test 报错 E0382 borrow of moved value\n根因：session_id 被提前 move\nAssistant: 解法：改为 session_id.clone()'}
                style={{ minHeight: 130 }}
              />
              <div className="row">
                <button className="secondary" onClick={() => runRetroImport(false)}>预览提炼结果</button>
                <button className="primary" onClick={() => runRetroImport(true)}>一键提炼并入库 L1</button>
                <button className="secondary" onClick={() => scanLocalSessions(false)}>扫描本机 Claude / CodeAgent 历史（预览）</button>
                <button className="secondary" onClick={() => scanLocalSessions(true)}>扫描并全部入库</button>
              </div>
            </div>

            {scanResult && (
              <div className="card">
                <h3>本机历史会话扫描结果（扫描 {scanResult.scannedFiles} 个文件 · 候选 {scanResult.proposalCount} 条 · 入库 {scanResult.createdCount} 条）</h3>
                <pre>{JSON.stringify(scanResult.proposals, null, 2)}</pre>
              </div>
            )}

            {retroResult && (
              <div className="card">
                <h3>提炼结果（会话 {retroResult.sessionId} · 候选 {retroResult.proposals?.length || 0} 条 · 新入库 {retroResult.createdMemories?.length || 0} 条）</h3>
                <pre>{JSON.stringify(retroResult, null, 2)}</pre>
              </div>
            )}

            <h3>本地已采集的 L0 会话（{sessions.length}）</h3>
            {sessions.map((s) => (
              <div key={s.sessionId} className="card">
                <div className="row spread">
                  <div>
                    <span className={`pill ${s.distilled ? 'p-team' : 'p-repo'}`}>{s.distilled ? '已提炼' : '待提炼'}</span>
                    <strong>{s.sessionId}</strong>
                    <span className="muted"> · {s.agentType} · {s.eventCount} 条事件 · {s.repoId || '跨仓'}</span>
                  </div>
                  <div className="row">
                    <button className="secondary" onClick={() => distillRecordedSession(s.sessionId, false)}>预览</button>
                    <button className="primary" onClick={() => distillRecordedSession(s.sessionId, true)}>提炼入库</button>
                  </div>
                </div>
              </div>
            ))}
            {sessions.length === 0 && <div className="muted">暂无已采集 L0 会话，可在上方直接粘贴历史对话体验，或运行 `memoria distill --scan-claude`。</div>}
          </section>
        )}

        {tab === 'lab' && (
          <section>
            <h2>检索实验室（Exact + BM25 + Dense + RRF）</h2>
            <div className="card form-box">
              <div className="form-grid">
                <input value={labQuery} onChange={(e) => setLabQuery(e.target.value)} placeholder="Query / 意图" />
                <input value={labRepo} onChange={(e) => setLabRepo(e.target.value)} placeholder="Repo" />
                <input value={labFile} onChange={(e) => setLabFile(e.target.value)} placeholder="File Path" />
                <input value={labTech} onChange={(e) => setLabTech(e.target.value)} placeholder="Tech Stack" />
              </div>
              <button className="primary" onClick={handleExplain}>执行多路检索分析</button>
            </div>
            {labResult && (
              <div className="card">
                <div className="muted">Trace: {labResult.traceId} · 耗时 {labResult.latencyMs?.toFixed(2)}ms · Tokens {labResult.tokensUsed}/{labResult.tokenBudget}</div>
                <h3>最终注入内容</h3>
                <pre>{labResult.injection || '（无召回结果 / 负样本拒答）'}</pre>
                <h3>过滤与冲突 ({labResult.filtered?.length || 0})</h3>
                <pre>{JSON.stringify(labResult.filtered, null, 2)}</pre>
              </div>
            )}
          </section>
        )}

        {tab === 'promote' && (
          <section>
            <h2>知识晋升（脱敏预览 + 确定性门禁）</h2>
            <div className="card form-box">
              <div className="row">
                <input value={promId} onChange={(e) => setPromId(e.target.value)} placeholder="记忆 ID" style={{ maxWidth: 340 }} />
                <select value={promTarget} onChange={(e) => setPromTarget(e.target.value as any)} style={{ maxWidth: 160 }}>
                  <option value="L2-Repo">L2-Repo</option>
                  <option value="L2-Team">L2-Team</option>
                </select>
                <button className="secondary" onClick={handlePreviewPromote}>门禁与脱敏预览</button>
                <button className="primary" onClick={handleSubmitPromote}>授权提交</button>
              </div>
              {promPreview && <pre>{JSON.stringify(promPreview, null, 2)}</pre>}
            </div>
            <h3>晋升记录</h3>
            <pre>{JSON.stringify(promotions, null, 2)}</pre>
          </section>
        )}

        {tab === 'embedding' && (
          <section>
            <h2>Embedding 与本地模型配置</h2>
            <div className="card form-box">
              <div className="form-grid">
                <div>
                  <div className="muted" style={{ marginBottom: 4 }}>模型运行方式（全本地离线支持）</div>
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
                    <option value="builtin">内置轻量哈希向量 (builtin · 零依赖即用)</option>
                    <option value="onnx">预装本地 ONNX 小模型 (onnx · BGE-small-zh 离线)</option>
                    <option value="local-http">本机 Ollama / llama.cpp / vLLM (local-http)</option>
                  </select>
                </div>
                <div>
                  <div className="muted" style={{ marginBottom: 4 }}>运行模式</div>
                  <select value={embEnabled ? 'on' : 'off'} onChange={(e) => setEmbEnabled(e.target.value === 'on')}>
                    <option value="on">标准模式（BM25 + Dense 向量混合）</option>
                    <option value="off">轻量模式（仅 FTS5 BM25 + Exact，关闭模型）</option>
                  </select>
                </div>

                {embProvider === 'local-http' && (
                  <>
                    <div>
                      <div className="muted" style={{ marginBottom: 4 }}>本机服务地址（OpenAI 兼容 /v1）</div>
                      <input value={embBaseUrl} onChange={(e) => setEmbBaseUrl(e.target.value)} placeholder="http://127.0.0.1:11434/v1" />
                    </div>
                    <div>
                      <div className="muted" style={{ marginBottom: 4 }}>模型名称</div>
                      <input value={embModel} onChange={(e) => setEmbModel(e.target.value)} placeholder="bge-m3 / nomic-embed-text" />
                    </div>
                  </>
                )}

                {embProvider === 'onnx' && (
                  <>
                    <div>
                      <div className="muted" style={{ marginBottom: 4 }}>预装离线模型目录（含 model.onnx &amp; tokenizer.json）</div>
                      <input value={embModelDir} onChange={(e) => setEmbModelDir(e.target.value)} placeholder="./models/bge-small-zh-v1.5" />
                    </div>
                    <div>
                      <div className="muted" style={{ marginBottom: 4 }}>模型标识</div>
                      <input value={embModel} onChange={(e) => setEmbModel(e.target.value)} placeholder="bge-small-zh-v1.5" />
                    </div>
                  </>
                )}

                <div>
                  <div className="muted" style={{ marginBottom: 4 }}>向量维度</div>
                  <input type="number" value={embDim} onChange={(e) => setEmbDim(Number(e.target.value))} />
                </div>
                <div>
                  <div className="muted" style={{ marginBottom: 4 }}>空闲自动卸载（秒）</div>
                  <input type="number" value={embIdle} onChange={(e) => setEmbIdle(Number(e.target.value))} />
                </div>
              </div>

              <div className="row" style={{ marginTop: 6 }}>
                <button className="primary" onClick={saveEmbeddingConfig}>保存并热生效</button>
                <button className="secondary" onClick={testEmbedding}>测试推理延迟</button>
                <button className="secondary" onClick={async () => {
                  const r = await api<any>('/index/rebuild', { method: 'POST' });
                  setEmbMsg(`向量索引重建完成，共索引 ${r.rebuilt} 条记忆。`);
                  loadEmbedding();
                }}>重建向量索引</button>
              </div>
              {embMsg && <div className="pill p-team" style={{ padding: '6px 12px', fontSize: 12 }}>{embMsg}</div>}
              {embTestResult && (
                <pre>{JSON.stringify(embTestResult, null, 2)}</pre>
              )}
            </div>

            <div className="card">
              <div className="muted" style={{ marginBottom: 8 }}>
                实时运行状态 · 命名空间：{embStatus?.worker?.namespace || '-'} · 已索引向量：{embStatus?.indexedVectors ?? 0} ·
                ONNX 特性：{embStatus?.worker?.onnxCompiled ? '已编译' : '未编译'} ·
                离线模型目录：{embStatus?.worker?.modelDirReady ? '已就绪' : '未检测到'}
              </div>
              <pre>{JSON.stringify(embStatus, null, 2)}</pre>
            </div>
          </section>
        )}

        {tab === 'privacy' && (
          <section>
            <h2>数据与隐私</h2>
            <div className="card">
              <p className="muted">L0 原始轨迹与 L1 个人记忆默认只保存在您的本机 SQLite。</p>
              <div className="row">
                <button className="primary" onClick={async () => {
                  const data = await api('/privacy/export');
                  const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
                  const a = document.createElement('a');
                  a.href = URL.createObjectURL(blob);
                  a.download = 'memoria-export.json';
                  a.click();
                }}>导出个人记忆 (JSON)</button>
                <button className="danger" onClick={() => api('/privacy/purge-events', { method: 'POST', body: JSON.stringify({ olderThanDays: 30 }) })}>清理 30 天前 L0 事件</button>
              </div>
            </div>
          </section>
        )}
      </main>
    </div>
  );
}
