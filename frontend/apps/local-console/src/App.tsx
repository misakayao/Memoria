import React, { useEffect, useMemo, useState } from 'react';
import { api, bootstrapToken, setStoredToken } from './api';

type Tab = 'memories' | 'extract' | 'recall' | 'settings';
type SettingsSubTab = 'model' | 'share' | 'privacy';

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
  const [tab, setTab] = useState<Tab>('memories');
  const [settingsSub, setSettingsSub] = useState<SettingsSubTab>('model');
  const [error, setError] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  const [dashboard, setDashboard] = useState<any>(null);
  const [memories, setMemories] = useState<Memory[]>([]);
  const [filterQ, setFilterQ] = useState('');
  const [selectedRepo, setSelectedRepo] = useState<string>('ALL');
  const [showCreateForm, setShowCreateForm] = useState(false);

  // 新建表单
  const [pool, setPool] = useState<'L1-Personal' | 'L1-Repo'>('L1-Personal');
  const [memoryType, setMemoryType] = useState('EXPERIENCE');
  const [title, setTitle] = useState('');
  const [repoId, setRepoId] = useState('');
  const [problem, setProblem] = useState('');
  const [solution, setSolution] = useState('');
  const [errorCodes, setErrorCodes] = useState('');
  const [techStack, setTechStack] = useState('');

  // 记忆详情 & 编辑抽屉 & Skill 预览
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
  const [skillPreview, setSkillPreview] = useState<{ slug: string; markdown: string } | null>(null);

  // 提取记忆（本机扫描 & 手动粘贴）
  const [scanSource, setScanSource] = useState('all');
  const [scanning, setScanning] = useState(false);
  const [scanResult, setScanResult] = useState<any>(null);
  const [retroContent, setRetroContent] = useState('');
  const [retroName, setRetroName] = useState('');
  const [retroRepo, setRetroRepo] = useState('');
  const [retroResult, setRetroResult] = useState<any>(null);
  const [showPasteBox, setShowPasteBox] = useState(false);

  // 模拟召回
  const [labQuery, setLabQuery] = useState('');
  const [labRepo, setLabRepo] = useState('');
  const [labResult, setLabResult] = useState<any>(null);

  // 设置：分享给团队（晋升）
  const [promId, setPromId] = useState('');
  const [promTarget, setPromTarget] = useState<'L2-Repo' | 'L2-Team'>('L2-Repo');
  const [promPreview, setPromPreview] = useState<any>(null);
  const [promotions, setPromotions] = useState<any[]>([]);

  // 设置：语义搜索模型
  const [embStatus, setEmbStatus] = useState<any>(null);
  const [embProvider, setEmbProvider] = useState('builtin');
  const [embEnabled, setEmbEnabled] = useState(true);
  const [embBaseUrl, setEmbBaseUrl] = useState('http://127.0.0.1:11434/v1');
  const [embModel, setEmbModel] = useState('bge-m3');
  const [embModelDir, setEmbModelDir] = useState('./models/bge-small-zh-v1.5');
  const [embDim, setEmbDim] = useState(256);
  const [embIdle, setEmbIdle] = useState(600);
  const [embTestResult, setEmbTestResult] = useState<any>(null);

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

  const loadPromotions = async () => {
    try {
      setError(null);
      setPromotions(await api('/promotions'));
    } catch (e: any) {
      setError(e.message);
    }
  };

  const loadEmbedding = async () => {
    try {
      setError(null);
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

  useEffect(() => {
    if (!token) return;
    if (tab === 'memories') loadMemories();
    if (tab === 'settings' && settingsSub === 'model') loadEmbedding();
    if (tab === 'settings' && settingsSub === 'share') loadPromotions();
  }, [tab, settingsSub, token]);

  // 自动提取所有项目分组用于顶部标签筛选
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
    if (selectedRepo === 'ALL') return memories;
    if (selectedRepo === 'PERSONAL') return memories.filter((m) => !m.scope?.repoId);
    return memories.filter((m) => m.scope?.repoId === selectedRepo);
  }, [memories, selectedRepo]);

  const handleSaveToken = () => {
    setStoredToken(tokenInput);
    setToken(tokenInput.trim());
  };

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
          pool: repoId.trim() ? 'L1-Repo' : pool,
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
    setToast('已删除该条记忆');
    await loadMemories();
  };

  const handleFeedback = async (id: string, positive: boolean) => {
    const res = await api<any>(`/memories/${id}/feedback`, {
      method: 'POST',
      body: JSON.stringify({ positive }),
    });
    if (res.autoQuarantined) {
      setError('该记忆连续多次被标记无用，已自动暂停注入（可在卡片上随时恢复）。');
    } else {
      setToast(positive ? '已标记有用，后续会优先召回' : '已标记无用，后续会降低权重');
    }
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
        body: JSON.stringify({ sourceType: evType, sourceId: evSourceId.trim(), summary: evSummary.trim() || undefined }),
      });
      setEvSourceId('');
      setEvSummary('');
      setToast('已补充验证记录');
      setDetailData(await api<any>(`/memories/${id}`));
    } catch (e: any) {
      setError(e.message);
    }
  };

  const generateSkill = async (id: string) => {
    try {
      setError(null);
      const res = await api<any>(`/memories/${id}/synthesize-skill`, { method: 'POST' });
      setSkillPreview({ slug: res.slug, markdown: res.markdown });
    } catch (e: any) {
      setError(e.message);
    }
  };

  const scanLocalSessions = async (commit: boolean) => {
    try {
      setError(null);
      setScanning(true);
      const res = await api<any>('/sessions/scan-local', {
        method: 'POST',
        body: JSON.stringify({ source: scanSource, commit }),
      });
      setScanResult(res);
      setToast(
        commit
          ? `扫描完成：检查 ${res.scannedFiles} 个会话，新增 ${res.createdCount} 条记忆`
          : `预览完成：发现 ${res.proposalCount} 条有价值的候选经验（尚未入库）`
      );
      if (commit) await loadMemories();
    } catch (e: any) {
      setError(e.message);
    } finally {
      setScanning(false);
    }
  };

  const runRetroImport = async (commit: boolean) => {
    try {
      setError(null);
      const res = await api<any>('/sessions/import', {
        method: 'POST',
        body: JSON.stringify({
          content: retroContent,
          sessionName: retroName || undefined,
          repoId: retroRepo || undefined,
          commit,
        }),
      });
      setRetroResult(res);
      if (commit) {
        setToast(`已从粘贴内容提炼并入库 ${res.createdMemories?.length || 0} 条记忆`);
        await loadMemories();
      }
    } catch (e: any) {
      setError(e.message);
    }
  };

  const seedDemo = async () => {
    try {
      setError(null);
      const res = await api<any>('/demo/seed', { method: 'POST' });
      setToast(`已写入 ${res.created} 条示例记忆`);
      await loadMemories();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const handleRecall = async () => {
    if (!labQuery.trim()) return;
    try {
      setError(null);
      const res = await api<any>('/retrieve/explain', {
        method: 'POST',
        body: JSON.stringify({
          query: labQuery,
          repoId: labRepo || undefined,
        }),
      });
      setLabResult(res);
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
      setToast('搜索模型配置已保存并生效');
      await loadEmbedding();
    } catch (e: any) {
      setError(e.message);
    }
  };

  const testEmbedding = async () => {
    try {
      setError(null);
      setEmbTestResult(await api('/embedding/test', { method: 'POST', body: JSON.stringify({}) }));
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
        })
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
      setToast('已提交分享申请');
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
          <p>AI 编程记忆助手</p>
        </div>
        <nav>
          {(
            [
              ['memories', '📚 我的记忆'],
              ['extract', '✨ 提取记忆'],
              ['recall', '🔍 模拟召回'],
              ['settings', '⚙️ 设置与分享'],
            ] as [Tab, string][]
          ).map(([k, label]) => (
            <button key={k} className={tab === k ? 'active' : ''} onClick={() => setTab(k)}>
              {label}
            </button>
          ))}
        </nav>
        <div className="slogan">
          <div style={{ marginBottom: 8, color: 'var(--text)', fontWeight: 600 }}>本机状态</div>
          <div>已沉淀记忆：{memories.length} 条</div>
          <div>项目数：{repoGroups.repos.length} 个</div>
          <div style={{ marginTop: 10 }}>
            <span>一人踩坑，多次复用；跨工具共享记忆。</span>
          </div>
        </div>
      </aside>

      <main className="main">
        {!token && (
          <div className="banner">
            请输入本地访问 Token（默认运行 <code>memoria console</code> 会自动填入）：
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

        {/* 1. 我的记忆（默认首页） */}
        {tab === 'memories' && (
          <section>
            <div className="row spread" style={{ marginBottom: 14 }}>
              <div>
                <h2 style={{ marginBottom: 4 }}>我的记忆库</h2>
                <div className="muted">
                  工作原理：① 从历史会话「提取记忆」 → ② 沉淀在这里随时修正 → ③ 下次用 OpenCode / Codex / Claude 写代码时自动注入给 AI
                </div>
              </div>
              <div className="row">
                <button className="secondary" onClick={() => setTab('extract')}>✨ 去提取本机记忆</button>
                <button className="primary" onClick={() => setShowCreateForm((v) => !v)}>
                  {showCreateForm ? '收起表单' : '+ 手动记一条'}
                </button>
              </div>
            </div>

            {showCreateForm && (
              <div className="card form-box" style={{ borderColor: 'var(--accent)' }}>
                <strong>手动记录一条经验</strong>
                <div className="form-grid">
                  <input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="一句话标题（如：Windows 下 subprocess 调 opencode 需用 shutil.which）" />
                  <input value={repoId} onChange={(e) => setRepoId(e.target.value)} placeholder="所属项目（留空表示所有项目通用）" />
                  <select value={memoryType} onChange={(e) => setMemoryType(e.target.value)}>
                    <option value="EXPERIENCE">经验总结</option>
                    <option value="TROUBLESHOOTING">排障避坑</option>
                    <option value="CONSTRAINT">强制规范</option>
                    <option value="PREFERENCE">个人偏好（仅本机）</option>
                  </select>
                  <input value={errorCodes} onChange={(e) => setErrorCodes(e.target.value)} placeholder="关联错误码（可选，如 E0382, FileNotFoundError）" />
                </div>
                <textarea value={problem} onChange={(e) => setProblem(e.target.value)} placeholder="遇到了什么问题 / 适用场景？" />
                <textarea value={solution} onChange={(e) => setSolution(e.target.value)} placeholder="最终怎么解决的 / 下次该怎么做？" />
                <div className="row">
                  <button className="primary" onClick={handleCreate}>保存</button>
                  <button className="secondary" onClick={() => setShowCreateForm(false)}>取消</button>
                </div>
              </div>
            )}

            {/* 搜索 + 按项目一键筛选 */}
            <div className="card" style={{ padding: 12 }}>
              <div className="row" style={{ marginBottom: 10 }}>
                <input
                  value={filterQ}
                  onChange={(e) => setFilterQ(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && loadMemories()}
                  placeholder="按关键词搜索记忆（如：4bit、Harness、opencodeSessionId）..."
                  style={{ flex: 1 }}
                />
                <button className="secondary" onClick={loadMemories}>搜索</button>
                {filterQ && (
                  <button className="secondary" onClick={() => { setFilterQ(''); setTimeout(loadMemories, 0); }}>清空</button>
                )}
              </div>
              <div className="row" style={{ flexWrap: 'wrap', gap: 6 }}>
                <button
                  className={selectedRepo === 'ALL' ? 'primary' : 'secondary'}
                  onClick={() => setSelectedRepo('ALL')}
                >
                  全部 ({memories.length})
                </button>
                {repoGroups.personalCount > 0 && (
                  <button
                    className={selectedRepo === 'PERSONAL' ? 'primary' : 'secondary'}
                    onClick={() => setSelectedRepo('PERSONAL')}
                  >
                    个人通用 ({repoGroups.personalCount})
                  </button>
                )}
                {repoGroups.repos.map(([repo, count]) => (
                  <button
                    key={repo}
                    className={selectedRepo === repo ? 'primary' : 'secondary'}
                    onClick={() => setSelectedRepo(repo)}
                  >
                    项目：{repo} ({count})
                  </button>
                ))}
              </div>
            </div>

            {visibleMemories.length === 0 && (
              <div className="card" style={{ textAlign: 'center', padding: 32 }}>
                <div style={{ fontSize: 16, marginBottom: 8 }}>这里还没有记忆</div>
                <div className="muted" style={{ marginBottom: 16 }}>
                  你可以一键扫描本机 OpenCode / Codex / Claude / Antigravity 的历史会话，或先写入 3 条示例体验。
                </div>
                <div className="row" style={{ justifyContent: 'center' }}>
                  <button className="primary" onClick={() => setTab('extract')}>✨ 扫描本机历史会话</button>
                  <button className="secondary" onClick={seedDemo}>写入 3 条示例记忆</button>
                </div>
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
                        {TRUST_LABEL[m.trust] || m.trust} · 已复用 {m.hitCount} 次
                      </span>
                      {m.state === 'QUARANTINED' && (
                        <span className="pill" style={{ background: 'rgba(235,87,87,.2)', color: '#f59b9b' }}>已暂停注入</span>
                      )}
                    </div>
                    <div style={{ fontSize: 15, fontWeight: 600 }}>{m.title}</div>
                  </div>
                  <div className="row" style={{ flexShrink: 0 }}>
                    <button className="secondary" title="这条记忆有用" onClick={() => handleFeedback(m.id, true)}>👍 {m.positiveFeedback || 0}</button>
                    <button className="secondary" title="这条记忆没用" onClick={() => handleFeedback(m.id, false)}>👎 {m.negativeFeedback || 0}</button>
                    {m.state === 'QUARANTINED' && <button className="primary" onClick={() => handleRestore(m.id)}>恢复</button>}
                    <button className="secondary" onClick={() => openDetail(m.id)}>{expandedId === m.id ? '收起' : '编辑'}</button>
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
                      <div className="muted">直接修改内容（保存后自动更新版本并重建搜索向量）</div>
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
                      <div className="muted" style={{ marginBottom: 6 }}>补充验证来源（可选，如 PR 编号、CI 任务号）</div>
                      <div className="row">
                        <select value={evType} onChange={(e) => setEvType(e.target.value)} style={{ width: 110 }}>
                          <option value="CI">CI</option>
                          <option value="PR">PR</option>
                          <option value="REVIEW">Review</option>
                          <option value="DTS">缺陷单</option>
                        </select>
                        <input value={evSourceId} onChange={(e) => setEvSourceId(e.target.value)} placeholder="编号（如 PR-128）" style={{ width: 180 }} />
                        <input value={evSummary} onChange={(e) => setEvSummary(e.target.value)} placeholder="备注说明" style={{ flex: 1 }} />
                        <button className="secondary" onClick={() => submitEvidence(m.id)}>添加</button>
                      </div>
                    </div>
                  </div>
                )}
              </div>
            ))}

            {skillPreview && (
              <div className="card" style={{ borderColor: 'var(--orange)' }}>
                <div className="row spread">
                  <strong>已生成可复用 Skill：{skillPreview.slug}</strong>
                  <div className="row">
                    <button className="secondary" onClick={() => { navigator.clipboard.writeText(skillPreview.markdown); setToast('已复制到剪贴板'); }}>复制</button>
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

        {/* 2. 提取记忆 */}
        {tab === 'extract' && (
          <section>
            <h2 style={{ marginBottom: 4 }}>从历史会话提取记忆</h2>
            <p className="muted" style={{ marginBottom: 14 }}>
              自动扫描你电脑上已有的 AI 编程工具历史记录，过滤闲聊和废话，只提炼有复用价值的排障根因与工程方案。
            </p>

            <div className="card form-box">
              <strong>方式一：一键扫描本机 AI 工具历史（推荐）</strong>
              <div className="row" style={{ flexWrap: 'wrap' }}>
                <select value={scanSource} onChange={(e) => setScanSource(e.target.value)} style={{ maxWidth: 260 }}>
                  <option value="all">扫描全部本机工具（自动发现）</option>
                  <option value="opencode">仅扫描 OpenCode（opencode.db）</option>
                  <option value="codex">仅扫描 Codex CLI（~/.codex）</option>
                  <option value="claude">仅扫描 Claude Code（~/.claude）</option>
                  <option value="codeagent">仅扫描 CodeAgentCLI（~/.cac）</option>
                  <option value="antigravity">仅扫描 Antigravity</option>
                </select>
                <button className="secondary" disabled={scanning} onClick={() => scanLocalSessions(false)}>
                  {scanning ? '扫描中...' : '先预览看看'}
                </button>
                <button className="primary" disabled={scanning} onClick={() => scanLocalSessions(true)}>
                  {scanning ? '提取中...' : '扫描并直接入库'}
                </button>
              </div>
            </div>

            {scanResult && (
              <div style={{ marginTop: 14 }}>
                <div className="row spread" style={{ marginBottom: 10 }}>
                  <strong>
                    扫描结果：共检查 {scanResult.scannedFiles} 个会话 · 发现 {scanResult.proposalCount} 条有价值经验 · 本次新入库 {scanResult.createdCount} 条
                  </strong>
                  {scanResult.createdCount > 0 && (
                    <button className="primary" onClick={() => setTab('memories')}>去记忆库查看 →</button>
                  )}
                </div>
                {(scanResult.proposals || []).map((item: any, idx: number) => {
                  const d = item.proposal?.draft || {};
                  const op = item.proposal?.operation || 'ADD';
                  return (
                    <div key={idx} className="card" style={{ marginBottom: 10 }}>
                      <div className="row spread">
                        <div>
                          <span className="pill p-repo">{item.source}</span>
                          {d.repoId && <span className="pill p-personal">项目：{d.repoId}</span>}
                          <span className="pill p-team">{op === 'NOOP' ? '已存在(去重)' : op === 'UPDATE' ? '更新已有' : '新经验'}</span>
                          <strong>{d.title}</strong>
                        </div>
                      </div>
                      <div style={{ marginTop: 8, fontSize: 13, lineHeight: 1.6 }}>
                        {d.problem && <div><span className="muted">问题：</span>{d.problem}</div>}
                        {d.rootCause && <div><span className="muted">根因：</span>{d.rootCause}</div>}
                        {d.solution && <div><span className="muted">方案：</span>{d.solution}</div>}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}

            <div className="card" style={{ marginTop: 14 }}>
              <div className="row spread">
                <div>
                  <strong>方式二：手动粘贴一段对话或排障日志</strong>
                  <div className="muted">适用于从网页、聊天窗口或其他未自动扫描的工具里复制的内容</div>
                </div>
                <button className="secondary" onClick={() => setShowPasteBox((v) => !v)}>
                  {showPasteBox ? '收起' : '展开粘贴框'}
                </button>
              </div>
              {showPasteBox && (
                <div className="form-box" style={{ marginTop: 12 }}>
                  <div className="form-grid">
                    <input value={retroName} onChange={(e) => setRetroName(e.target.value)} placeholder="给这段记录起个名字（可选）" />
                    <input value={retroRepo} onChange={(e) => setRetroRepo(e.target.value)} placeholder="所属项目名（可选，留空为通用）" />
                  </div>
                  <textarea
                    value={retroContent}
                    onChange={(e) => setRetroContent(e.target.value)}
                    placeholder="直接把对话内容或报错+解决过程粘贴到这里..."
                    style={{ minHeight: 130 }}
                  />
                  <div className="row">
                    <button className="secondary" onClick={() => runRetroImport(false)}>预览效果</button>
                    <button className="primary" onClick={() => runRetroImport(true)}>提炼并入库</button>
                  </div>
                  {retroResult && (
                    <div style={{ marginTop: 10 }}>
                      <div className="muted">提炼出 {retroResult.proposals?.length || 0} 条候选，入库 {retroResult.createdMemories?.length || 0} 条：</div>
                      {(retroResult.proposals || []).map((p: any, i: number) => (
                        <div key={i} className="card" style={{ marginTop: 8 }}>
                          <strong>{p.draft?.title}</strong>
                          <div style={{ marginTop: 6, fontSize: 13 }}>
                            <div><span className="muted">问题：</span>{p.draft?.problem}</div>
                            {p.draft?.rootCause && <div><span className="muted">根因：</span>{p.draft?.rootCause}</div>}
                            <div><span className="muted">解法：</span>{p.draft?.solution}</div>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          </section>
        )}

        {/* 3. 模拟召回 */}
        {tab === 'recall' && (
          <section>
            <h2 style={{ marginBottom: 4 }}>模拟 AI 自动召回</h2>
            <p className="muted" style={{ marginBottom: 14 }}>
              输入你正在写代码或排查的问题，立即测试知微会挑出哪几条历史记忆注入给 AI（以及耗时与 Token 占用）。
            </p>
            <div className="card form-box">
              <div className="form-grid">
                <input
                  value={labQuery}
                  onChange={(e) => setLabQuery(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && handleRecall()}
                  placeholder="输入你的问题，例如：4bit 量化 MSE 怎么优化 / Windows 下调用 opencode 报错"
                />
                <input value={labRepo} onChange={(e) => setLabRepo(e.target.value)} placeholder="限定项目名（可选，如 2026_huawei）" />
              </div>
              <button className="primary" onClick={handleRecall}>测试召回效果</button>
            </div>

            {labResult && (
              <div className="card">
                <div className="muted" style={{ marginBottom: 10 }}>
                  耗时 {labResult.latencyMs?.toFixed(1)}ms · 注入占用 {labResult.tokensUsed}/{labResult.tokenBudget} Tokens
                </div>
                <strong style={{ display: 'block', marginBottom: 8 }}>AI 实际会看到的记忆上下文：</strong>
                <pre>{labResult.injection || '（未命中相关历史记忆 — 不会向 AI 注入无关干扰）'}</pre>
              </div>
            )}
          </section>
        )}

        {/* 4. 设置与分享 */}
        {tab === 'settings' && (
          <section>
            <h2 style={{ marginBottom: 12 }}>设置与分享</h2>
            <div className="row" style={{ marginBottom: 14 }}>
              <button className={settingsSub === 'model' ? 'primary' : 'secondary'} onClick={() => setSettingsSub('model')}>
                语义搜索模型
              </button>
              <button className={settingsSub === 'share' ? 'primary' : 'secondary'} onClick={() => setSettingsSub('share')}>
                分享给团队
              </button>
              <button className={settingsSub === 'privacy' ? 'primary' : 'secondary'} onClick={() => setSettingsSub('privacy')}>
                数据导出与清理
              </button>
            </div>

            {settingsSub === 'model' && (
              <div className="card form-box">
                <div className="muted">默认使用内置零依赖轻量向量，完全离线可用；也可切换为本机 Ollama 或离线 ONNX 模型提升语义召回精度。</div>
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
                      <option value="builtin">内置轻量向量（零依赖，推荐默认）</option>
                      <option value="onnx">本机离线 ONNX 模型（BGE-small-zh）</option>
                      <option value="local-http">本机 Ollama / vLLM 服务</option>
                    </select>
                  </div>
                  <div>
                    <div className="muted" style={{ marginBottom: 4 }}>语义搜索开关</div>
                    <select value={embEnabled ? 'on' : 'off'} onChange={(e) => setEmbEnabled(e.target.value === 'on')}>
                      <option value="on">开启（关键词 + 语义混合搜索）</option>
                      <option value="off">仅关键词搜索（极致省资源）</option>
                    </select>
                  </div>
                  {embProvider === 'local-http' && (
                    <>
                      <input value={embBaseUrl} onChange={(e) => setEmbBaseUrl(e.target.value)} placeholder="http://127.0.0.1:11434/v1" />
                      <input value={embModel} onChange={(e) => setEmbModel(e.target.value)} placeholder="bge-m3 / nomic-embed-text" />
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
                  <button className="secondary" onClick={testEmbedding}>测试速度</button>
                  <button className="secondary" onClick={async () => {
                    const r = await api<any>('/index/rebuild', { method: 'POST' });
                    setToast(`已重新索引 ${r.rebuilt} 条记忆`);
                    loadEmbedding();
                  }}>重建索引</button>
                </div>
                {embTestResult && (
                  <div className="muted">
                    测试结果：{embTestResult.ok ? `正常 · ${embTestResult.dimension} 维 · 耗时 ${embTestResult.latencyMs?.toFixed(2)}ms` : `失败：${embTestResult.error}`}
                  </div>
                )}
                {embStatus && (
                  <div className="muted">
                    当前已索引向量：{embStatus.indexedVectors ?? 0} 条 · 数据库占用：{dashboard ? `${(dashboard.stats.dbSizeBytes / 1024).toFixed(1)} KB` : '-'}
                  </div>
                )}
              </div>
            )}

            {settingsSub === 'share' && (
              <div className="card form-box">
                <div className="muted">把你本机验证过的经验脱敏后分享到团队/仓库共享池（默认所有记忆都只留在你本机，必须手动点击才会共享）。</div>
                <div className="row">
                  <input value={promId} onChange={(e) => setPromId(e.target.value)} placeholder="记忆 ID（可从记忆卡片“编辑→分享给团队”自动带入）" style={{ flex: 1 }} />
                  <select value={promTarget} onChange={(e) => setPromTarget(e.target.value as any)} style={{ width: 160 }}>
                    <option value="L2-Repo">仓库共享池</option>
                    <option value="L2-Team">团队共享池</option>
                  </select>
                  <button className="secondary" onClick={handlePreviewPromote}>脱敏预览</button>
                  <button className="primary" onClick={handleSubmitPromote}>确认分享</button>
                </div>
                {promPreview && (
                  <div style={{ marginTop: 10 }}>
                    <div className="muted">检查结果：{promPreview.report?.eligible ? '✓ 满足分享条件' : '✗ 尚不满足条件（需补充验证证据）'}</div>
                    <pre>{JSON.stringify(promPreview.report, null, 2)}</pre>
                  </div>
                )}
                {promotions.length > 0 && (
                  <div style={{ marginTop: 10 }}>
                    <div className="muted">已提交记录：{promotions.length} 条</div>
                  </div>
                )}
              </div>
            )}

            {settingsSub === 'privacy' && (
              <div className="card form-box">
                <div className="muted">
                  你的所有原始会话和个人记忆默认只保存在本机 SQLite 中，不会自动上传。你可以随时备份导出或清理旧日志。
                </div>
                <div className="muted">
                  命令行接入多工具：<code>memoria init</code> · 本地体检：<code>memoria doctor</code>
                </div>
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
                    setToast(`已清理 ${r.deleted} 条 30 天前的临时事件日志`);
                  }}>清理 30 天前临时日志</button>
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
