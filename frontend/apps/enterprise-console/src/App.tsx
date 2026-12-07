import { useEffect, useState } from 'react';
import { api, getJwt, setJwt } from './api';

type Tab = 'overview' | 'orgs' | 'knowledge' | 'governance' | 'wisdom' | 'skills' | 'audit';

export default function App() {
  const [jwt, setJwtState] = useState<string>(() => getJwt());
  const [tab, setTab] = useState<Tab>('overview');
  const [orgId, setOrgId] = useState('');
  const [error, setError] = useState<string | null>(null);

  const [analytics, setAnalytics] = useState<any>(null);
  const [orgs, setOrgs] = useState<any[]>([]);
  const [teams, setTeams] = useState<any[]>([]);
  const [memories, setMemories] = useState<any[]>([]);
  const [promotions, setPromotions] = useState<any[]>([]);
  const [audits, setAudits] = useState<any[]>([]);
  const [crossStats, setCrossStats] = useState<any>(null);
  const [genResult, setGenResult] = useState<any>(null);
  const [skills, setSkills] = useState<any[]>([]);

  const [orgName, setOrgName] = useState('');
  const [orgCode, setOrgCode] = useState('');
  const [teamName, setTeamName] = useState('');
  const [teamCode, setTeamCode] = useState('');

  const devLogin = async () => {
    try {
      setError(null);
      const res = await fetch('/api/v1/auth/dev-token', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ userId: 'platform-admin' }),
      }).then((r) => r.json());
      if (res.token) {
        setJwt(res.token);
        setJwtState(res.token);
      } else {
        setError(res.error || '登录失败');
      }
    } catch (e: any) {
      setError(e.message);
    }
  };

  const refresh = async () => {
    if (!jwt) return;
    try {
      setError(null);
      const qs = orgId ? `?orgId=${encodeURIComponent(orgId)}` : '';
      const [a, o] = await Promise.all([api<any>(`/analytics${qs}`), api<any[]>('/orgs')]);
      setAnalytics(a);
      setOrgs(o);
      const curOrg = orgId || (o[0]?.id ?? '');
      if (!orgId && curOrg) setOrgId(curOrg);
      if (curOrg) {
        const [t, m, p, au, cs, sk] = await Promise.all([
          api<any[]>(`/orgs/${curOrg}/teams`),
          api<any[]>(`/memories?orgId=${curOrg}`),
          api<any[]>(`/promotions?orgId=${curOrg}`),
          api<any[]>(`/audit-logs?orgId=${curOrg}`).catch(() => []),
          api<any>(`/orgs/${curOrg}/cross-team-stats`).catch(() => null),
          api<any[]>(`/skills?orgId=${curOrg}`).catch(() => []),
        ]);
        setTeams(t);
        setMemories(m);
        setPromotions(p);
        setAudits(au);
        setCrossStats(cs);
        setSkills(sk);
      }
    } catch (e: any) {
      setError(e.message);
    }
  };

  useEffect(() => {
    refresh();
  }, [jwt, tab, orgId]);

  const createOrg = async () => {
    await api('/orgs', { method: 'POST', body: JSON.stringify({ name: orgName, code: orgCode }) });
    setOrgName('');
    setOrgCode('');
    refresh();
  };

  const createTeam = async () => {
    if (!orgId) return;
    await api(`/orgs/${orgId}/teams`, { method: 'POST', body: JSON.stringify({ name: teamName, code: teamCode }) });
    setTeamName('');
    setTeamCode('');
    refresh();
  };

  const actMemory = async (id: string, action: 'activate' | 'quarantine' | 'rollback' | 'revalidate') => {
    await api(`/memories/${id}/${action}`, { method: 'POST', body: JSON.stringify({ reason: `console ${action}` }) });
    refresh();
  };

  const synthesizeSkill = async (id: string) => {
    await api(`/memories/${id}/synthesize-skill`, { method: 'POST' });
    setTab('skills');
    refresh();
  };

  const publishSkill = async (id: string) => {
    await api(`/skills/${id}/publish`, { method: 'POST' });
    refresh();
  };

  const runGeneralize = async (commit: boolean) => {
    if (!orgId) return;
    const res = await api(`/orgs/${orgId}/generalize`, { method: 'POST', body: JSON.stringify({ commit }) });
    setGenResult(res);
    refresh();
  };

  const sweepExpired = async () => {
    if (!orgId) return;
    await api(`/orgs/${orgId}/sweep-expired`, { method: 'POST' });
    refresh();
  };

  const reviewPromotion = async (id: string, action: 'approve' | 'reject') => {
    await api(`/promotions/${id}/${action}`, { method: 'POST', body: JSON.stringify({ note: `console ${action}` }) });
    refresh();
  };

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <h1>知微 · 企业知识平台</h1>
          <p>Team Knowledge &amp; Organization Wisdom</p>
        </div>
        <nav>
          {(
            [
              ['overview', '组织总览'],
              ['orgs', '组织 / 团队 / 仓库'],
              ['knowledge', '共享知识 (L2 / L3)'],
              ['governance', '知识治理工作台'],
              ['wisdom', 'L3 组织智慧 & 泛化'],
              ['skills', '能力固化 (Skills)'],
              ['audit', '审计日志'],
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
          一人踩坑，多人免疫。
        </div>
      </aside>

      <main className="main">
        <div className="card row spread">
          <div className="row">
            <span className="muted">当前组织:</span>
            <select value={orgId} onChange={(e) => setOrgId(e.target.value)} style={{ width: 220 }}>
              <option value="">选择组织</option>
              {orgs.map((o) => (
                <option key={o.id} value={o.id}>{o.name} ({o.code})</option>
              ))}
            </select>
            <button className="secondary" onClick={refresh}>刷新</button>
          </div>
          <div className="row">
            <input
              value={jwt}
              onChange={(e) => { setJwt(e.target.value); setJwtState(e.target.value); }}
              placeholder="JWT Bearer Token"
              style={{ width: 220 }}
            />
            <button className="secondary" onClick={devLogin}>开发模式登录</button>
          </div>
        </div>

        {error && <div className="banner">{error}</div>}

        {tab === 'overview' && analytics && (
          <section>
            <h2>企业知识复利总览</h2>
            <div className="grid">
              <div className="card"><div className="muted">组织数</div><div className="kpi">{analytics.organizations}</div></div>
              <div className="card"><div className="muted">团队数</div><div className="kpi">{analytics.teams}</div></div>
              <div className="card"><div className="muted">仓库数</div><div className="kpi">{analytics.repositories}</div></div>
              <div className="card c-repo"><div className="muted">L2-Repo 仓库知识</div><div className="kpi">{analytics.l2RepoMemories}</div></div>
              <div className="card c-team"><div className="muted">L2-Team 团队知识</div><div className="kpi">{analytics.l2TeamMemories}</div></div>
              <div className="card c-org"><div className="muted">L3-Org 组织智慧</div><div className="kpi">{analytics.l3OrgMemories}</div></div>
              <div className="card"><div className="muted">Canary 灰度中</div><div className="kpi">{analytics.canaryMemories}</div></div>
              <div className="card"><div className="muted">待审晋升包</div><div className="kpi">{analytics.pendingPromotions}</div></div>
            </div>
          </section>
        )}

        {tab === 'orgs' && (
          <section>
            <h2>组织与团队管理</h2>
            <div className="card row">
              <input value={orgName} onChange={(e) => setOrgName(e.target.value)} placeholder="组织名称" />
              <input value={orgCode} onChange={(e) => setOrgCode(e.target.value)} placeholder="组织编码" />
              <button className="primary" onClick={createOrg}>创建组织</button>
            </div>
            <div className="card row">
              <input value={teamName} onChange={(e) => setTeamName(e.target.value)} placeholder="团队名称" />
              <input value={teamCode} onChange={(e) => setTeamCode(e.target.value)} placeholder="团队编码" />
              <button className="primary" onClick={createTeam}>在当前组织创建团队</button>
            </div>
            <div className="card"><h3>当前组织团队 ({teams.length})</h3><pre>{JSON.stringify(teams, null, 2)}</pre></div>
          </section>
        )}

        {tab === 'knowledge' && (
          <section>
            <h2>共享知识（L2-Repo / L2-Team / L3-Org）</h2>
            {memories.map((m) => (
              <div key={m.id} className="card">
                <div className="row spread">
                  <div>
                    <span className={`pill ${m.pool === 'L3-Org' ? 'p-org' : m.pool === 'L2-Team' ? 'p-team' : 'p-repo'}`}>{m.pool}</span>
                    <span className="pill p-team">{m.state} · {m.priority}</span>
                    <strong>{m.title}</strong>
                  </div>
                  <div className="row">
                    {m.state !== 'ACTIVE' && <button className="primary" onClick={() => actMemory(m.id, 'activate')}>转正激活</button>}
                    {m.state === 'EXPIRED' && <button className="secondary" onClick={() => actMemory(m.id, 'revalidate')}>复验续期</button>}
                    <button className="secondary" onClick={() => synthesizeSkill(m.id)}>固化 Skill</button>
                    {m.state !== 'QUARANTINED' && <button className="danger" onClick={() => actMemory(m.id, 'rollback')}>级联回滚</button>}
                  </div>
                </div>
                <div className="muted" style={{ marginTop: 6 }}>{m.problem} → {m.solution}</div>
              </div>
            ))}
          </section>
        )}

        {tab === 'governance' && (
          <section>
            <h2>知识治理工作台（晋升审核 &amp; 共识聚类）</h2>
            {promotions.map((p) => (
              <div key={p.id} className="card">
                <div className="row spread">
                  <div>
                    <span className="pill p-team">{p.sourcePool} → {p.targetPool}</span>
                    <strong>{p.package?.title}</strong>
                    <span className="muted"> ({p.status})</span>
                  </div>
                  {p.status === 'PENDING' && (
                    <div className="row">
                      <button className="primary" onClick={() => reviewPromotion(p.id, 'approve')}>批准进入 Canary</button>
                      <button className="danger" onClick={() => reviewPromotion(p.id, 'reject')}>拒绝</button>
                    </div>
                  )}
                </div>
                <div className="muted" style={{ marginTop: 6 }}>聚类簇: {p.clusterKey} · 贡献者: {p.contributorHash}</div>
              </div>
            ))}
          </section>
        )}

        {tab === 'wisdom' && (
          <section>
            <h2>Organization Wisdom · 跨团队知识泛化与复利</h2>
            <div className="card row">
              <button className="secondary" onClick={() => runGeneralize(false)}>扫描跨团队泛化候选 (≥3 团队)</button>
              <button className="primary" onClick={() => runGeneralize(true)}>提交生成 L3-Org (Canary)</button>
              <button className="secondary" onClick={sweepExpired}>扫描并标记过期知识</button>
            </div>
            {crossStats && (
              <div className="card">
                <h3>跨团队知识复利统计</h3>
                <pre>{JSON.stringify(crossStats, null, 2)}</pre>
              </div>
            )}
            {genResult && (
              <div className="card">
                <h3>泛化扫描结果</h3>
                <pre>{JSON.stringify(genResult, null, 2)}</pre>
              </div>
            )}
          </section>
        )}

        {tab === 'skills' && (
          <section>
            <h2>Memory → Knowledge → Capability / Skill 资产库</h2>
            {skills.map((s) => (
              <div key={s.id} className="card">
                <div className="row spread">
                  <div>
                    <span className="pill p-org">{s.status}</span>
                    <strong>{s.name}</strong> <span className="muted">({s.slug})</span>
                  </div>
                  {s.status !== 'PUBLISHED' && (
                    <button className="primary" onClick={() => publishSkill(s.id)}>发布至组织能力库</button>
                  )}
                </div>
                <pre style={{ marginTop: 10 }}>{s.markdown}</pre>
              </div>
            ))}
            {skills.length === 0 && <div className="muted">暂无 Skill 资产，可在「共享知识」中点击“固化 Skill”生成。</div>}
          </section>
        )}

        {tab === 'audit' && (
          <section>
            <h2>全局审计日志</h2>
            <div className="card"><pre>{JSON.stringify(audits, null, 2)}</pre></div>
          </section>
        )}
      </main>
    </div>
  );
}
