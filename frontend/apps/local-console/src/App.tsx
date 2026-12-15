import React, { useEffect, useMemo, useState } from 'react';
import {
  Alert,
  App as AntApp,
  Avatar,
  Badge,
  Button,
  Card,
  Col,
  Collapse,
  ConfigProvider,
  Divider,
  Drawer,
  Empty,
  Input,
  InputNumber,
  Layout,
  Menu,
  Modal,
  Popconfirm,
  Progress,
  Row,
  Segmented,
  Select,
  Space,
  Statistic,
  Switch,
  Tabs,
  Tag,
  Timeline,
  Tooltip,
  Typography,
  theme as antdTheme,
} from 'antd';
import zhCN from 'antd/locale/zh_CN';
import {
  Activity,
  ArrowRight,
  BookMarked,
  Bot,
  Brain,
  Check,
  Copy,
  Cpu,
  Database,
  Download,
  FileCode2,
  FileText,
  FolderGit2,
  Inbox,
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

const { Sider, Header, Content } = Layout;
const { Title, Text } = Typography;

type Tab = 'memories' | 'inbox' | 'tools' | 'settings';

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
  tags?: string[];
  scope: { repoId?: string; errorCodes: string[]; techStack: string[] };
}

interface InboxItem {
  uid: string;
  source: string;
  sessionId: string;
  usedLlm?: boolean;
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

const TYPE_META: Record<string, { label: string; color: string }> = {
  EXPERIENCE: { label: '经验', color: 'green' },
  TROUBLESHOOTING: { label: '排障', color: 'orange' },
  CONSTRAINT: { label: '规范', color: 'red' },
  CONVENTION: { label: '约定', color: 'cyan' },
  PREFERENCE: { label: '偏好', color: 'purple' },
  WORKFLOW: { label: '流程', color: 'blue' },
};

const TRUST_LABEL: Record<string, string> = {
  VERIFIED: '已验证',
  OBSERVED: '实测',
  UNVERIFIED: '待确认',
};

const TOOL_BRAND: Record<string, { abbr: string; bg: string; color: string }> = {
  opencode: { abbr: 'OC', bg: '#10b981', color: '#fff' },
  codex: { abbr: 'CX', bg: '#3b82f6', color: '#fff' },
  claude: { abbr: 'CC', bg: '#f59e0b', color: '#fff' },
  codeagent: { abbr: 'CA', bg: '#7c5cff', color: '#fff' },
  gemini: { abbr: 'GM', bg: '#0ea5e9', color: '#fff' },
  cursor: { abbr: 'CR', bg: '#ec4899', color: '#fff' },
};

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
  const [mode, setMode] = useState<'dark' | 'light'>(() =>
    localStorage.getItem('memoria_theme') === 'light' ? 'light' : 'dark'
  );

  useEffect(() => {
    document.documentElement.setAttribute('data-theme', mode);
    localStorage.setItem('memoria_theme', mode);
  }, [mode]);

  const isDark = mode === 'dark';

  return (
    <ConfigProvider
      locale={zhCN}
      theme={{
        algorithm: isDark ? antdTheme.darkAlgorithm : antdTheme.defaultAlgorithm,
        token: {
          colorPrimary: '#6c5ce7',
          colorInfo: '#3b82f6',
          borderRadius: 10,
          colorBgLayout: isDark ? '#0b0e14' : '#f4f6fa',
          colorBgContainer: isDark ? '#121621' : '#ffffff',
          colorBgElevated: isDark ? '#171c2a' : '#ffffff',
          colorBorderSecondary: isDark ? 'rgba(255,255,255,0.08)' : 'rgba(15,23,42,0.08)',
          fontFamily:
            '"Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif',
        },
        components: {
          Layout: {
            siderBg: isDark ? '#0f131d' : '#ffffff',
            headerBg: isDark ? 'rgba(15, 19, 29, 0.88)' : 'rgba(255, 255, 255, 0.9)',
          },
          Menu: {
            itemBg: 'transparent',
            subMenuItemBg: 'transparent',
            itemSelectedBg: isDark ? 'rgba(108, 92, 231, 0.2)' : 'rgba(108, 92, 231, 0.1)',
            itemSelectedColor: isDark ? '#c4b5fd' : '#6c5ce7',
            itemBorderRadius: 10,
            itemMarginInline: 10,
            itemHeight: 42,
          },
          Card: {
            borderRadiusLG: 14,
          },
        },
      }}
    >
      <AntApp>
        <ConsoleShell mode={mode} setMode={setMode} />
      </AntApp>
    </ConfigProvider>
  );
}

function ConsoleShell({
  mode,
  setMode,
}: {
  mode: 'dark' | 'light';
  setMode: React.Dispatch<React.SetStateAction<'dark' | 'light'>>;
}) {
  const { message } = AntApp.useApp();
  const isDark = mode === 'dark';

  const [token, setToken] = useState(bootstrapToken());
  const [tokenInput, setTokenInput] = useState(token);
  const [tab, setTab] = useState<Tab>('memories');
  const [settingsTab, setSettingsTab] = useState('llm');
  const [error, setError] = useState<string | null>(null);

  const [dashboard, setDashboard] = useState<any>(null);
  const [memories, setMemories] = useState<Memory[]>([]);

  // 1. 工具与动态
  const [toolsData, setToolsData] = useState<{ proxyUrl: string; tools: any[] } | null>(null);
  const [activity, setActivity] = useState<{ recentMemories: any[]; recentSessions: any[] } | null>(null);
  const [connectingId, setConnectingId] = useState<string | null>(null);

  // 2. 收件箱（支持后台分段深读 + 断点续扫 + 实时分析日志）
  const [scanSource, setScanSource] = useState('all');
  const [scanMaxSessions, setScanMaxSessions] = useState(60);
  const [scanIncremental, setScanIncremental] = useState(true);
  const [checkpointStats, setCheckpointStats] = useState<{ totalScanned: number; llmScanned: number; ruleScanned: number }>({
    totalScanned: 0,
    llmScanned: 0,
    ruleScanned: 0,
  });
  const [showScanLogs, setShowScanLogs] = useState(true);
  const [scanning, setScanning] = useState(false);
  const [scanJob, setScanJob] = useState<any>(null);
  const [inbox, setInbox] = useState<InboxItem[]>([]);
  const [dismissedUids, setDismissedUids] = useState<Record<string, boolean>>({});
  const [selectedInboxUid, setSelectedInboxUid] = useState<string | null>(null);
  const [scanMeta, setScanMeta] = useState<{ scanned: number; found: number } | null>(null);
  const [pasteModalOpen, setPasteModalOpen] = useState(false);
  const [importingFile, setImportingFile] = useState(false);
  const [refiningId, setRefiningId] = useState<string | null>(null);
  const [retroName, setRetroName] = useState('');
  const [retroRepo, setRetroRepo] = useState('');
  const [retroContent, setRetroContent] = useState('');

  // 3. 记忆库 + 新建弹窗 + 详情抽屉
  const [filterQ, setFilterQ] = useState('');
  const [selectedRepo, setSelectedRepo] = useState<string>('ALL');
  const [selectedType, setSelectedType] = useState<string>('ALL');
  const [createModalOpen, setCreateModalOpen] = useState(false);
  const [title, setTitle] = useState('');
  const [repoId, setRepoId] = useState('');
  const [memoryType, setMemoryType] = useState('EXPERIENCE');
  const [problem, setProblem] = useState('');
  const [solution, setSolution] = useState('');
  const [errorCodes, setErrorCodes] = useState('');

  const [drawerMemId, setDrawerMemId] = useState<string | null>(null);
  const [drawerData, setDrawerData] = useState<any>(null);
  const [drawerTab, setDrawerTab] = useState('read');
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
  const [llmTesting, setLlmTesting] = useState(false);
  const [llmTestResult, setLlmTestResult] = useState<any>(null);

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

  const [diagQuery, setDiagQuery] = useState('');
  const [diagRepo, setDiagRepo] = useState('');
  const [diagResult, setDiagResult] = useState<any>(null);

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

  const loadCheckpointStats = async () => {
    try {
      const st = await api<any>('/sessions/checkpoints');
      setCheckpointStats({
        totalScanned: st.totalScanned || 0,
        llmScanned: st.llmScanned || 0,
        ruleScanned: st.ruleScanned || 0,
      });
    } catch {
      /* ignore */
    }
  };

  const resetCheckpoints = async (onlyRule = false) => {
    try {
      const res = await api<any>('/sessions/checkpoints/reset', {
        method: 'POST',
        body: JSON.stringify({ onlyRule }),
      });
      if (res.stats) setCheckpointStats(res.stats);
      message.success(`已清理 ${res.cleared} 条扫描断点记录`);
    } catch (e: any) {
      message.error(`清理失败：${e.message}`);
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
    loadLlmConfig();
    loadCheckpointStats();
    // 若后台已有扫描任务在跑（例如刷新页面），自动续接进度与日志
    api<any>('/sessions/scan-job')
      .then((job) => {
        if (job && (job.running || (job.processed || 0) > 0)) {
          setScanJob(job);
          if (job.running) setScanning(true);
          if ((job.proposals || []).length > 0) {
            syncJobProposalsToInbox(job, {});
          }
        }
      })
      .catch(() => {});
  }, [token]);

  useEffect(() => {
    if (!token) return;
    if (tab === 'inbox') {
      loadLlmConfig();
      loadCheckpointStats();
    }
    if (tab === 'tools') loadToolsAndActivity();
    if (tab === 'settings' && settingsTab === 'llm') loadLlmConfig();
    if (tab === 'settings' && settingsTab === 'model') loadEmbedding();
    if (tab === 'settings' && settingsTab === 'share') loadPromotions();
  }, [tab, settingsTab, token]);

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

  const handleConnectTool = async (toolId: string, toolName: string) => {
    try {
      setConnectingId(toolId);
      const res = await api<any>('/tools/connect', {
        method: 'POST',
        body: JSON.stringify({ toolId }),
      });
      message.success(`${toolName} 接入成功：${res.message}（重启工具后生效）`);
      await loadToolsAndActivity();
    } catch (e: any) {
      message.error(`接入失败：${e.message}`);
    } finally {
      setConnectingId(null);
    }
  };

  const syncJobProposalsToInbox = (job: any, dismissed: Record<string, boolean>) => {
    const items: InboxItem[] = (job.proposals || [])
      .map((x: any, idx: number) => {
        const d = x.proposal?.draft || {};
        const uid = `job-${x.sessionId}-${idx}`;
        return {
          uid,
          source: x.source || '本机历史',
          sessionId: x.sessionId || '',
          usedLlm: !!x.usedLlm || (d.tags || []).includes('llm-distilled'),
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
      })
      .filter((it: InboxItem) => !dismissed[it.uid]);
    setInbox((prev) => {
      const manualItems = prev.filter((x) => !x.uid.startsWith('job-'));
      const editedMap = new Map(prev.map((x) => [x.uid, x]));
      const merged = items.map((it) => {
        const old = editedMap.get(it.uid);
        return old?.editing ? old : it;
      });
      return [...manualItems, ...merged];
    });
  };

  useEffect(() => {
    if (!token || !scanning) return;
    const timer = window.setInterval(async () => {
      try {
        const job = await api<any>('/sessions/scan-job');
        setScanJob(job);
        if (job.checkpointStats) setCheckpointStats(job.checkpointStats);
        syncJobProposalsToInbox(job, dismissedUids);
        if (!job.running) {
          setScanning(false);
          setScanMeta({ scanned: job.processed || 0, found: (job.proposals || []).length });
          loadCheckpointStats();
          if ((job.proposals || []).length > 0) {
            message.success(`扫描完成：共提炼 ${job.proposals.length} 条候选（✨ LLM ${job.llmHits} 条 / 规则 ${job.ruleHits} 条）`);
          } else {
            message.info(`扫描完成（检查 ${job.processed} 个会话，跳过已深扫 ${job.skippedCached || 0} 个），暂无新增记忆`);
          }
        }
      } catch {
        /* ignore transient poll */
      }
    }, 1000);
    return () => window.clearInterval(timer);
  }, [token, scanning, dismissedUids]);

  const scanIntoInbox = async () => {
    try {
      setDismissedUids({});
      setScanning(true);
      const job = await api<any>('/sessions/scan-job', {
        method: 'POST',
        body: JSON.stringify({
          source: scanSource,
          maxSessions: scanMaxSessions,
          incremental: scanIncremental,
        }),
      });
      setScanJob(job);
      setShowScanLogs(true);
      message.info(`已启动后台扫描（引擎：${job.engine}），结果将实时进入收件箱`);
    } catch (e: any) {
      setScanning(false);
      message.error(e.message);
    }
  };

  const cancelScanJob = async () => {
    try {
      await api('/sessions/scan-job/cancel', { method: 'POST' });
      message.info('正在停止扫描...');
    } catch {
      /* ignore */
    }
  };

  const handleRefineMemory = async (id: string) => {
    try {
      setRefiningId(id);
      await api(`/memories/${id}/refine`, { method: 'POST' });
      message.success('大模型精炼重写完成，版本已更新！');
      setDrawerData(await api<any>(`/memories/${id}`));
      await loadMemories();
    } catch (e: any) {
      message.error(e.message);
    } finally {
      setRefiningId(null);
    }
  };

  const handleUploadExportFile = async (file: File) => {
    try {
      setImportingFile(true);
      const content = await file.text();
      const res = await api<any>('/sessions/import-export', {
        method: 'POST',
        body: JSON.stringify({ filename: file.name, content, commit: false, maxConversations: 50 }),
      });
      const items: InboxItem[] = (res.proposals || [])
        .filter((x: any) => x.proposal?.operation !== 'NOOP')
        .map((x: any, idx: number) => {
          const d = x.proposal?.draft || {};
          return {
            uid: `exp-${x.sessionId}-${idx}-${Date.now()}`,
            source: x.source || file.name,
            sessionId: x.sessionId || '',
            operation: x.proposal?.operation || 'ADD',
            title: d.title || '导出提炼经验',
            repoId: d.repoId || '',
            memoryType: d.memoryType || 'EXPERIENCE',
            problem: d.problem || '',
            rootCause: d.rootCause || '',
            solution: d.solution || '',
            antiPattern: d.antiPattern || '',
            errorCodes: d.errorCodes || [],
          };
        });
      if (items.length === 0) {
        message.info(`已扫描 ${res.scannedConversations} 段导出对话，未发现新的高价值工程记忆`);
      } else {
        setInbox((prev) => [...items, ...prev]);
        setSelectedInboxUid(items[0].uid);
        message.success(`从 ${file.name} 扫描 ${res.scannedConversations} 段对话，提炼出 ${items.length} 条待审记忆`);
      }
    } catch (e: any) {
      message.error(`导入失败：${e.message}`);
    } finally {
      setImportingFile(false);
    }
  };

  const extractPasteToInbox = async () => {
    if (!retroContent.trim()) {
      message.warning('请粘贴对话内容或排障日志');
      return;
    }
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
        message.warning('未识别出明确的工程问题与解法');
      } else {
        setInbox((prev) => [...items, ...prev]);
        setSelectedInboxUid(items[0].uid);
        setRetroContent('');
        setPasteModalOpen(false);
        message.success(`已提炼 ${items.length} 条候选放入收件箱`);
      }
    } catch (e: any) {
      message.error(e.message);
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
          tags: item.usedLlm
            ? ['inbox-approved', 'llm-distilled', item.source.toLowerCase()]
            : ['inbox-approved', item.source.toLowerCase()],
        }),
      });
      setDismissedUids((d) => ({ ...d, [item.uid]: true }));
      setInbox((prev) => {
        const next = prev.filter((x) => x.uid !== item.uid);
        if (selectedInboxUid === item.uid) setSelectedInboxUid(next[0]?.uid || null);
        return next;
      });
      message.success(`已收入记忆库：${item.title}`);
      await loadMemories();
    } catch (e: any) {
      message.error(e.message);
    }
  };

  const ignoreInboxItem = (uid: string) => {
    setDismissedUids((d) => ({ ...d, [uid]: true }));
    setInbox((prev) => {
      const next = prev.filter((x) => x.uid !== uid);
      if (selectedInboxUid === uid) setSelectedInboxUid(next[0]?.uid || null);
      return next;
    });
    message.info('已忽略该候选');
  };

  const updateInboxItem = (uid: string, patch: Partial<InboxItem>) => {
    setInbox((prev) => prev.map((x) => (x.uid === uid ? { ...x, ...patch } : x)));
  };

  const openDrawer = async (id: string, initialTab = 'read') => {
    try {
      setDrawerMemId(id);
      setDrawerTab(initialTab);
      const d = await api<any>(`/memories/${id}`);
      setDrawerData(d);
      setEditTitle(d.memory.title || '');
      setEditProblem(d.memory.problem || '');
      setEditRootCause(d.memory.rootCause || '');
      setEditSolution(d.memory.solution || '');
      setEditAnti(d.memory.antiPattern || '');
    } catch (e: any) {
      message.error(e.message);
    }
  };

  const closeDrawer = () => {
    setDrawerMemId(null);
    setDrawerData(null);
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
      message.success('修改已保存，版本号已递增并重建向量索引');
      setDrawerData(await api<any>(`/memories/${id}`));
      setDrawerTab('read');
      await loadMemories();
    } catch (e: any) {
      message.error(e.message);
    }
  };

  const submitEvidence = async (id: string) => {
    if (!evSourceId.trim()) {
      message.warning('请填写证据编号（如 PR-128 / CI-9901）');
      return;
    }
    try {
      await api(`/memories/${id}/evidence`, {
        method: 'POST',
        body: JSON.stringify({
          sourceType: evType,
          sourceId: evSourceId.trim(),
          summary: evSummary.trim() || undefined,
        }),
      });
      setEvSourceId('');
      setEvSummary('');
      message.success('已补充验证证据');
      setDrawerData(await api<any>(`/memories/${id}`));
    } catch (e: any) {
      message.error(e.message);
    }
  };

  const handleCreate = async () => {
    if (!title.trim() && !problem.trim()) {
      message.warning('请至少填写标题或问题描述');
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
        }),
      });
      setTitle('');
      setProblem('');
      setSolution('');
      setErrorCodes('');
      setCreateModalOpen(false);
      message.success('已存入记忆库');
      await loadMemories();
    } catch (e: any) {
      message.error(e.message);
    }
  };

  const handleDelete = async (id: string) => {
    await api(`/memories/${id}`, { method: 'DELETE' });
    if (drawerMemId === id) closeDrawer();
    message.success('已删除该条记忆');
    await loadMemories();
  };

  const handleFeedback = async (id: string, positive: boolean, e?: React.MouseEvent) => {
    e?.stopPropagation();
    const res = await api<any>(`/memories/${id}/feedback`, {
      method: 'POST',
      body: JSON.stringify({ positive }),
    });
    if (res.autoQuarantined) {
      message.warning('连续负反馈触发熔断，已暂停注入');
    } else {
      message.success(positive ? '已标记有用' : '已降低召回权重');
    }
    await loadMemories();
    if (drawerMemId === id) setDrawerData(await api<any>(`/memories/${id}`));
  };

  const generateSkill = async (id: string, e?: React.MouseEvent) => {
    e?.stopPropagation();
    try {
      const res = await api<any>(`/memories/${id}/synthesize-skill`, { method: 'POST' });
      setExportPreview({
        title: `可执行 Skill · ${res.slug}`,
        filename: 'SKILL.md',
        markdown: res.markdown,
      });
    } catch (err: any) {
      message.error(err.message);
    }
  };

  const exportAgentsMd = async () => {
    try {
      const res = await api<any>('/export/agents-md', {
        method: 'POST',
        body: JSON.stringify({ repoId: selectedRepo === 'ALL' ? null : selectedRepo }),
      });
      setExportPreview({
        title: `AGENTS.md（含 ${res.count} 条有效记忆，可直接放入项目根目录）`,
        filename: 'AGENTS.md',
        markdown: res.markdown,
      });
    } catch (err: any) {
      message.error(err.message);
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
      message.success('精炼大模型配置已保存');
      await loadLlmConfig();
    } catch (e: any) {
      message.error(e.message);
    }
  };

  const testLlmConfig = async () => {
    try {
      setLlmTesting(true);
      setLlmTestResult(null);
      const r = await api<any>('/llm/test', {
        method: 'POST',
        body: JSON.stringify({
          enabled: true,
          baseUrl: llmBaseUrl.trim(),
          model: llmModel.trim(),
          apiKey: llmApiKey.trim(),
        }),
      });
      setLlmTestResult(r);
      if (r.ok) {
        message.success(`大模型连通正常（${r.latencyMs?.toFixed(0)}ms）`);
      } else {
        message.error(r.error || '连接失败');
      }
    } catch (e: any) {
      message.error(e.message);
    } finally {
      setLlmTesting(false);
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
      message.success('语义搜索配置已保存并热生效');
      await loadEmbedding();
    } catch (e: any) {
      message.error(e.message);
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
      message.error(e.message);
    }
  };

  const menuItems = [
    {
      key: 'memories',
      icon: <BookMarked size={16} />,
      label: (
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <span>我的记忆库</span>
          <Badge count={memories.length} showZero color={isDark ? '#2d3348' : '#e2e8f0'} style={{ color: isDark ? '#cbd5e1' : '#334155', boxShadow: 'none' }} />
        </div>
      ),
    },
    {
      key: 'inbox',
      icon: <Inbox size={16} />,
      label: (
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <span>待审收件箱</span>
          {inbox.length > 0 && <Badge count={inbox.length} color="#6c5ce7" />}
        </div>
      ),
    },
    {
      key: 'tools',
      icon: <Plug size={16} />,
      label: (
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <span>工具与动态</span>
          {connectedCount > 0 && <Badge count={connectedCount} color="#10b981" />}
        </div>
      ),
    },
    {
      key: 'settings',
      icon: <Settings size={16} />,
      label: '系统设置',
    },
  ];

  const borderColor = isDark ? 'rgba(255,255,255,0.08)' : 'rgba(15,23,42,0.08)';
  const blockTheme = isDark ? 'dark' : 'light';

  return (
    <Layout style={{ height: '100vh', overflow: 'hidden' }}>
      {/* 固定左侧边栏（绝不随右侧滚动） */}
      <Sider
        width={244}
        style={{
          height: '100vh',
          borderRight: `1px solid ${borderColor}`,
          display: 'flex',
          flexDirection: 'column',
        }}
      >
        <div style={{ height: '100%', display: 'flex', flexDirection: 'column' }}>
          <div style={{ padding: '18px 18px 14px', display: 'flex', alignItems: 'center', gap: 11, borderBottom: `1px solid ${borderColor}` }}>
            <div className="brand-mark">
              <Brain size={18} />
            </div>
            <div>
              <div style={{ fontWeight: 700, fontSize: 15.5, lineHeight: 1.2 }}>知微 · Memoria</div>
              <Text type="secondary" style={{ fontSize: 11.5 }}>AI 编程记忆工作台</Text>
            </div>
          </div>

          <div style={{ padding: '12px 18px 4px' }}>
            <Text type="secondary" style={{ fontSize: 11, fontWeight: 600, letterSpacing: '0.06em' }}>工作台</Text>
          </div>

          <Menu
            mode="inline"
            selectedKeys={[tab]}
            onClick={({ key }) => setTab(key as Tab)}
            items={menuItems}
            style={{ flex: 1, background: 'transparent' }}
          />

          <div style={{ padding: 14 }}>
            <Card size="small" style={{ borderRadius: 12 }}>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 6 }}>
                <Badge status="processing" text={<Text strong style={{ fontSize: 12.5 }}>Daemon 在线</Text>} />
                <Text type="secondary" style={{ fontSize: 11 }}>
                  {dashboard ? `${(dashboard.stats.dbSizeBytes / 1024).toFixed(0)} KB` : ''}
                </Text>
              </div>
              <Text type="secondary" style={{ fontSize: 12 }}>
                已接入 <Text strong>{connectedCount}</Text> 款工具 · 覆盖 <Text strong>{repoGroups.repos.length}</Text> 个项目
              </Text>
            </Card>
          </div>
        </div>
      </Sider>

      {/* 右侧主框架 */}
      <Layout style={{ height: '100vh', overflow: 'hidden' }}>
        {/* 固定顶部 Command Bar */}
        <Header
          style={{
            height: 60,
            lineHeight: 'normal',
            padding: '0 28px',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 16,
            borderBottom: `1px solid ${borderColor}`,
            backdropFilter: 'blur(16px)',
            flexShrink: 0,
          }}
        >
          <Input
            prefix={<Search size={15} style={{ opacity: 0.55 }} />}
            allowClear
            value={filterQ}
            onChange={(e) => setFilterQ(e.target.value)}
            onPressEnter={() => {
              setTab('memories');
              loadMemories();
            }}
            placeholder="搜索记忆标题、报错码或项目名（回车检索）..."
            style={{ width: 380, borderRadius: 10 }}
          />

          <Space size={10}>
            <Button
              type="primary"
              icon={<Sparkles size={14} />}
              loading={scanning}
              onClick={() => {
                setTab('inbox');
                scanIntoInbox();
              }}
            >
              扫描本机历史
            </Button>
            <Segmented
              value={mode}
              onChange={(v) => setMode(v as 'dark' | 'light')}
              options={[
                { value: 'light', icon: <Sun size={14} style={{ verticalAlign: '-2px' }} /> },
                { value: 'dark', icon: <Moon size={14} style={{ verticalAlign: '-2px' }} /> },
              ]}
            />
          </Space>
        </Header>

        {/* 唯一独立滚动的主内容画布 */}
        <Content style={{ overflowY: 'auto', padding: '24px 28px 60px' }}>
          <div style={{ maxWidth: 1220, margin: '0 auto' }}>
            {!token && (
              <Alert
                type="warning"
                showIcon
                style={{ marginBottom: 16, borderRadius: 12 }}
                message="需要连接本地 Daemon"
                description={
                  <Space style={{ marginTop: 8 }}>
                    <Input.Password
                      value={tokenInput}
                      onChange={(e) => setTokenInput(e.target.value)}
                      placeholder="粘贴 daemon.json 中的 Bearer Token"
                      style={{ width: 300 }}
                    />
                    <Button
                      type="primary"
                      onClick={() => {
                        setStoredToken(tokenInput);
                        setToken(tokenInput.trim());
                        message.success('已连接到本地 Daemon');
                      }}
                    >
                      连接
                    </Button>
                  </Space>
                }
              />
            )}

            {error && (
              <Alert
                type="error"
                showIcon
                closable
                onClose={() => setError(null)}
                message={error}
                style={{ marginBottom: 16, borderRadius: 12 }}
              />
            )}

            {/* ==================== 1. 我的记忆库 ==================== */}
            {tab === 'memories' && (
              <div key="memories" className="page-enter">
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', marginBottom: 18, flexWrap: 'wrap', gap: 12 }}>
                  <div>
                    <Title level={4} style={{ margin: 0 }}>我的记忆库</Title>
                    <Text type="secondary" style={{ fontSize: 13 }}>
                      点击任意卡片展开右侧抽屉查看完整根因、在线编辑、验证证据或导出 <code>SKILL.md</code>
                    </Text>
                  </div>
                  <Space>
                    <Button icon={<FileText size={14} />} onClick={exportAgentsMd}>
                      导出 AGENTS.md
                    </Button>
                    <Button type="primary" icon={<Plus size={14} />} onClick={() => setCreateModalOpen(true)}>
                      手动记一条
                    </Button>
                  </Space>
                </div>

                {/* 项目 + 类型筛选条 */}
                <Card size="small" style={{ marginBottom: 18 }}>
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 10 }}>
                    <Space wrap size={[6, 6]}>
                      <Tag.CheckableTag checked={selectedRepo === 'ALL'} onChange={() => setSelectedRepo('ALL')}>
                        全部 ({memories.length})
                      </Tag.CheckableTag>
                      {repoGroups.personalCount > 0 && (
                        <Tag.CheckableTag checked={selectedRepo === 'PERSONAL'} onChange={() => setSelectedRepo('PERSONAL')}>
                          个人通用 ({repoGroups.personalCount})
                        </Tag.CheckableTag>
                      )}
                      {repoGroups.repos.map(([repo, count]) => (
                        <Tag.CheckableTag key={repo} checked={selectedRepo === repo} onChange={() => setSelectedRepo(repo)}>
                          <FolderGit2 size={11} style={{ marginRight: 4, verticalAlign: '-1px' }} />
                          {repo} ({count})
                        </Tag.CheckableTag>
                      ))}
                    </Space>

                    <Select
                      value={selectedType}
                      onChange={setSelectedType}
                      style={{ width: 130 }}
                      options={[
                        { value: 'ALL', label: '全部类型' },
                        { value: 'TROUBLESHOOTING', label: '排障避坑' },
                        { value: 'EXPERIENCE', label: '工程经验' },
                        { value: 'CONSTRAINT', label: '强制规范' },
                        { value: 'PREFERENCE', label: '个人偏好' },
                      ]}
                    />
                  </div>
                </Card>

                {visibleMemories.length === 0 ? (
                  <Card>
                    <Empty description="当前筛选条件下暂无记忆">
                      <Button
                        type="primary"
                        icon={<Sparkles size={14} />}
                        onClick={() => {
                          setTab('inbox');
                          scanIntoInbox();
                        }}
                      >
                        扫描本机历史会话
                      </Button>
                    </Empty>
                  </Card>
                ) : (
                  <Row gutter={[16, 16]}>
                    {visibleMemories.map((m) => {
                      const tm = TYPE_META[m.memoryType] || { label: m.memoryType, color: 'default' };
                      return (
                        <Col xs={24} xl={12} key={m.id}>
                          <Card
                            hoverable
                            className="mem-card-ant"
                            onClick={() => openDrawer(m.id, 'read')}
                            style={{
                              borderColor: drawerMemId === m.id ? '#6c5ce7' : undefined,
                            }}
                            styles={{ body: { height: '100%', display: 'flex', flexDirection: 'column', justifyContent: 'space-between', gap: 12, padding: 18 } }}
                          >
                            <div style={{ display: 'grid', gap: 10 }}>
                              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
                                <Space size={4} wrap>
                                  <Tag bordered={false} color={m.scope?.repoId ? 'blue' : 'purple'}>
                                    {m.scope?.repoId ? m.scope.repoId : '个人通用'}
                                  </Tag>
                                  <Tag bordered={false} color={tm.color}>{tm.label}</Tag>
                                  {(m.tags || []).includes('llm-distilled') && (
                                    <Tag bordered={false} color="magenta">✨ LLM精炼</Tag>
                                  )}
                                  {m.state === 'QUARANTINED' && <Tag color="error">已暂停</Tag>}
                                </Space>
                                <Text type="secondary" style={{ fontSize: 12 }}>v{m.version}</Text>
                              </div>

                              <div className="mem-title-clamp">{m.title}</div>

                              <div className="mem-excerpt-clamp">
                                <RichText text={m.solution || m.rootCause || m.problem} />
                              </div>
                            </div>

                            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', paddingTop: 10, borderTop: `1px solid ${borderColor}` }}>
                              <Space size={2}>
                                <Tooltip title="标记有用">
                                  <Button type="text" size="small" icon={<ThumbsUp size={13} />} onClick={(e) => handleFeedback(m.id, true, e)}>
                                    {m.positiveFeedback || 0}
                                  </Button>
                                </Tooltip>
                                <Tooltip title="标记无用">
                                  <Button type="text" size="small" icon={<ThumbsDown size={13} />} onClick={(e) => handleFeedback(m.id, false, e)}>
                                    {m.negativeFeedback || 0}
                                  </Button>
                                </Tooltip>
                                <Tooltip title="导出为可执行 SKILL.md">
                                  <Button type="text" size="small" icon={<FileCode2 size={13} />} onClick={(e) => generateSkill(m.id, e)}>
                                    Skill
                                  </Button>
                                </Tooltip>
                              </Space>
                              <Text style={{ fontSize: 12.5, color: '#6c5ce7', fontWeight: 500, display: 'inline-flex', alignItems: 'center', gap: 4 }}>
                                详情 <ArrowRight size={13} />
                              </Text>
                            </div>
                          </Card>
                        </Col>
                      );
                    })}
                  </Row>
                )}
              </div>
            )}

            {/* ==================== 2. 待审收件箱（Triage 双栏） ==================== */}
            {tab === 'inbox' && (
              <div key="inbox" className="page-enter">
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', marginBottom: 18, flexWrap: 'wrap', gap: 12 }}>
                  <div>
                    <Title level={4} style={{ margin: 0 }}>待审收件箱</Title>
                    <Text type="secondary" style={{ fontSize: 13 }}>
                      从本机历史会话提炼出的候选经验先在这里把关，有用的点「收录」、废话直接「忽略」
                    </Text>
                  </div>
                  <Space wrap>
                    <Select
                      value={scanSource}
                      onChange={setScanSource}
                      style={{ width: 200 }}
                      options={[
                        { value: 'all', label: '全部本机工具' },
                        { value: 'opencode', label: '仅 OpenCode' },
                        { value: 'codex', label: '仅 ChatGPT / Codex 桌面端' },
                        { value: 'claude', label: '仅 Claude Code' },
                        { value: 'codeagent', label: '仅 CodeAgentCLI' },
                        { value: 'antigravity', label: '仅 Antigravity' },
                      ]}
                    />
                    <Select
                      value={scanMaxSessions}
                      onChange={setScanMaxSessions}
                      style={{ width: 136 }}
                      options={[
                        { value: 20, label: '最近 20 会话' },
                        { value: 60, label: '深度 60 会话' },
                        { value: 200, label: '深度 200 会话' },
                        { value: 0, label: '全部历史会话' },
                      ]}
                    />
                    <Button type="primary" icon={<Sparkles size={14} />} loading={scanning} onClick={scanIntoInbox}>
                      开始深度扫描
                    </Button>
                    {scanning && (
                      <Button danger onClick={cancelScanJob}>停止扫描</Button>
                    )}
                    <label style={{ display: 'inline-block' }}>
                      <input
                        type="file"
                        accept=".json,.jsonl,.md,.txt"
                        style={{ display: 'none' }}
                        onChange={(e) => {
                          const f = e.target.files?.[0];
                          if (f) handleUploadExportFile(f);
                          e.target.value = '';
                        }}
                      />
                      <Button
                        icon={<Download size={14} style={{ transform: 'rotate(180deg)' }} />}
                        loading={importingFile}
                        onClick={(e) => {
                          const input = (e.currentTarget.parentElement as HTMLElement)?.querySelector('input[type="file"]') as HTMLInputElement | null;
                          input?.click();
                        }}
                      >
                        导入 ChatGPT / Gemini 导出包
                      </Button>
                    </label>
                    <Button icon={<Plus size={14} />} onClick={() => setPasteModalOpen(true)}>
                      粘贴对话提炼
                    </Button>
                  </Space>
                </div>

                {!llmEnabled && (
                  <Alert
                    type="warning"
                    showIcon
                    style={{ marginBottom: 14, borderRadius: 12 }}
                    message="当前为「离线规则快扫」模式（未启用精炼大模型）"
                    description="离线规则仅提取显式报错/列表结论，可能遗漏长对话中的深层上下文。建议配置一个 OpenAI 兼容大模型以启用「分段精读」深度分析。"
                    action={
                      <Button
                        size="small"
                        type="primary"
                        onClick={() => {
                          setTab('settings');
                          setSettingsTab('llm');
                        }}
                      >
                        去配置大模型
                      </Button>
                    }
                  />
                )}

                <Card size="small" style={{ marginBottom: 14 }}>
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 10 }}>
                    <Space size={12} wrap>
                      <Tooltip title="开启后跳过内容未变且已深扫过的会话；启用 LLM 后会自动补扫之前仅用规则扫过的历史会话">
                        <Space size={6}>
                          <Switch size="small" checked={scanIncremental} onChange={setScanIncremental} />
                          <Text style={{ fontSize: 12.5 }}>增量断点续扫</Text>
                        </Space>
                      </Tooltip>
                      <Divider type="vertical" />
                      <Text type="secondary" style={{ fontSize: 12.5 }}>
                        累计已深扫 <Text strong>{checkpointStats.totalScanned}</Text> 个会话
                        （✨ LLM <Text strong>{checkpointStats.llmScanned}</Text> / 规则 {checkpointStats.ruleScanned}）
                      </Text>
                    </Space>
                    <Space size={8}>
                      {llmEnabled && (
                        <Tag bordered={false} color="magenta">✨ 当前精读模型：{llmModel}</Tag>
                      )}
                      {checkpointStats.totalScanned > 0 && (
                        <Popconfirm
                          title="清空全部扫描断点记录？"
                          description="清空后下次扫描将从头重新深度分析历史会话。"
                          onConfirm={() => resetCheckpoints(false)}
                          okText="清空重扫"
                          cancelText="取消"
                        >
                          <Button size="small" type="text">重置扫描断点</Button>
                        </Popconfirm>
                      )}
                    </Space>
                  </div>
                </Card>

                {scanJob && (scanJob.running || scanJob.processed > 0 || (scanJob.logs || []).length > 0) && (
                  <Card size="small" style={{ marginBottom: 16 }}>
                    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 8, flexWrap: 'wrap', gap: 8 }}>
                      <Space size={8} wrap>
                        <Tag color={scanJob.engine?.startsWith('LLM') ? 'magenta' : 'blue'}>
                          {scanJob.engine?.startsWith('LLM') ? `✨ ${scanJob.engine}` : `⚙️ ${scanJob.engine}`}
                        </Tag>
                        {scanJob.running && scanJob.chunkTotal > 0 && (
                          <Tag color="purple">分段精读 {scanJob.chunkCurrent}/{scanJob.chunkTotal}</Tag>
                        )}
                        <Text strong style={{ fontSize: 13 }}>{scanJob.currentLabel}</Text>
                      </Space>
                      <Space size={10}>
                        <Text type="secondary" style={{ fontSize: 12 }}>
                          会话 {scanJob.processed}/{scanJob.total || '?'}
                          {scanJob.skippedCached > 0 ? `（跳过已深扫 ${scanJob.skippedCached}）` : ''}
                          {' '}· ✨ LLM 命中 {scanJob.llmHits} · 规则 {scanJob.ruleHits}
                        </Text>
                        <Button type="link" size="small" style={{ padding: 0 }} onClick={() => setShowScanLogs((v) => !v)}>
                          {showScanLogs ? '收起日志' : `展开分析日志 (${(scanJob.logs || []).length})`}
                        </Button>
                        {!scanJob.running && (
                          <Button type="text" size="small" onClick={() => setScanJob(null)}>关闭</Button>
                        )}
                      </Space>
                    </div>
                    <Progress
                      percent={scanJob.total > 0 ? Math.round((scanJob.processed / scanJob.total) * 100) : scanJob.running ? 10 : 100}
                      status={scanJob.running ? 'active' : 'success'}
                      size="small"
                    />
                    {scanJob.lastLlmError && (
                      <Alert
                        type="warning"
                        showIcon
                        style={{ marginTop: 10 }}
                        message={`大模型调用出现 ${scanJob.llmErrors} 次异常`}
                        description={scanJob.lastLlmError}
                      />
                    )}
                    {showScanLogs && (scanJob.logs || []).length > 0 && (
                      <div
                        style={{
                          marginTop: 10,
                          maxHeight: 200,
                          overflowY: 'auto',
                          padding: '8px 10px',
                          borderRadius: 8,
                          background: isDark ? 'rgba(0,0,0,0.32)' : '#f8fafc',
                          border: `1px solid ${borderColor}`,
                          fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace',
                          fontSize: 11.5,
                          lineHeight: 1.6,
                        }}
                      >
                        {(scanJob.logs || []).slice().reverse().map((lg: any, i: number) => {
                          const color =
                            lg.level === 'hit'
                              ? '#10b981'
                              : lg.level === 'warn'
                              ? '#f59e0b'
                              : lg.level === 'skip'
                              ? '#94a3b8'
                              : isDark
                              ? '#cbd5e1'
                              : '#334155';
                          return (
                            <div key={`${lg.ts}-${i}`} style={{ color, whiteSpace: 'pre-wrap', wordBreak: 'break-word' }}>
                              <span style={{ opacity: 0.6 }}>[{lg.ts}]</span>{' '}
                              <span style={{ fontWeight: 600 }}>{lg.session}</span> · {lg.detail}
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </Card>
                )}

                {inbox.length === 0 ? (
                  <Card>
                    <Empty
                      image={Empty.PRESENTED_IMAGE_SIMPLE}
                      description={
                        scanMeta
                          ? `上次检查了 ${scanMeta.scanned} 个会话，所有高价值经验均已处理完毕`
                          : '收件箱是空的，扫描本机 OpenCode / Codex / Claude 历史挖掘尚未沉淀的经验'
                      }
                    >
                      <Button type="primary" icon={<Sparkles size={14} />} loading={scanning} onClick={scanIntoInbox}>
                        立即扫描本机历史
                      </Button>
                    </Empty>
                  </Card>
                ) : (
                  <Row gutter={16} align="top">
                    <Col xs={24} md={9}>
                      <Space direction="vertical" style={{ width: '100%' }} size={8}>
                        {inbox.map((item) => {
                          const active = activeInboxItem?.uid === item.uid;
                          return (
                            <Card
                              key={item.uid}
                              size="small"
                              hoverable
                              onClick={() => setSelectedInboxUid(item.uid)}
                              style={{
                                borderColor: active ? '#6c5ce7' : undefined,
                                background: active ? (isDark ? 'rgba(108,92,231,0.14)' : 'rgba(108,92,231,0.06)') : undefined,
                              }}
                            >
                              <Space size={4} style={{ marginBottom: 6 }}>
                                <Tag bordered={false} color="blue">{item.source}</Tag>
                                {item.usedLlm ? (
                                  <Tag bordered={false} color="magenta">✨ LLM</Tag>
                                ) : (
                                  <Tag bordered={false}>规则</Tag>
                                )}
                                {item.repoId && <Tag bordered={false} color="purple">{item.repoId}</Tag>}
                              </Space>
                              <div style={{ fontWeight: 600, fontSize: 13.5, lineHeight: 1.4 }}>{item.title}</div>
                            </Card>
                          );
                        })}
                      </Space>
                    </Col>

                    <Col xs={24} md={15} className="inbox-detail-sticky">
                      {activeInboxItem && (() => {
                        const activeIdx = inbox.findIndex((x) => x.uid === activeInboxItem.uid);
                        return (
                        <Card
                          title={
                            <Space wrap>
                              <Tag bordered={false} color="blue">{activeInboxItem.source}</Tag>
                              <Tag bordered={false} color="purple">{activeInboxItem.repoId || '个人通用'}</Tag>
                              <span>{activeInboxItem.title}</span>
                            </Space>
                          }
                          extra={
                            <Space>
                              <Button type="primary" icon={<Check size={14} />} onClick={() => acceptInboxItem(activeInboxItem)}>
                                收录
                              </Button>
                              <Button
                                icon={<Pencil size={14} />}
                                onClick={() => updateInboxItem(activeInboxItem.uid, { editing: !activeInboxItem.editing })}
                              >
                                {activeInboxItem.editing ? '预览' : '微调'}
                              </Button>
                              <Button danger icon={<X size={14} />} onClick={() => ignoreInboxItem(activeInboxItem.uid)}>
                                忽略
                              </Button>
                            </Space>
                          }
                        >
                          {!activeInboxItem.editing ? (
                            <Space direction="vertical" style={{ width: '100%' }} size={12}>
                              {activeInboxItem.problem && (
                                <div className={`detail-block ${blockTheme} b-problem`}>
                                  <span className="detail-block-label">场景 / 问题</span>
                                  <RichText text={activeInboxItem.problem} />
                                </div>
                              )}
                              {activeInboxItem.rootCause && (
                                <div className={`detail-block ${blockTheme} b-root`}>
                                  <span className="detail-block-label">根因分析</span>
                                  <RichText text={activeInboxItem.rootCause} />
                                </div>
                              )}
                              {activeInboxItem.solution && (
                                <div className={`detail-block ${blockTheme} b-solution`}>
                                  <span className="detail-block-label">结论 / 解法</span>
                                  <RichText text={activeInboxItem.solution} />
                                </div>
                              )}
                              {activeInboxItem.antiPattern && (
                                <div className={`detail-block ${blockTheme} b-anti`}>
                                  <span className="detail-block-label">避坑提醒</span>
                                  <RichText text={activeInboxItem.antiPattern} />
                                </div>
                              )}
                            </Space>
                          ) : (
                            <Space direction="vertical" style={{ width: '100%' }} size={10}>
                              <Input value={activeInboxItem.title} onChange={(e) => updateInboxItem(activeInboxItem.uid, { title: e.target.value })} addonBefore="标题" />
                              <Input value={activeInboxItem.repoId} onChange={(e) => updateInboxItem(activeInboxItem.uid, { repoId: e.target.value })} addonBefore="项目" placeholder="留空为个人通用" />
                              <Input.TextArea rows={3} value={activeInboxItem.problem} onChange={(e) => updateInboxItem(activeInboxItem.uid, { problem: e.target.value })} placeholder="场景 / 问题" />
                              <Input value={activeInboxItem.rootCause} onChange={(e) => updateInboxItem(activeInboxItem.uid, { rootCause: e.target.value })} addonBefore="根因" />
                              <Input.TextArea rows={4} value={activeInboxItem.solution} onChange={(e) => updateInboxItem(activeInboxItem.uid, { solution: e.target.value })} placeholder="结论 / 解法" />
                            </Space>
                          )}
                          <div
                            style={{
                              marginTop: 16,
                              paddingTop: 12,
                              borderTop: `1px solid ${borderColor}`,
                              display: 'flex',
                              justifyContent: 'space-between',
                              alignItems: 'center',
                            }}
                          >
                            <Text type="secondary" style={{ fontSize: 12 }}>
                              第 {activeIdx + 1} / {inbox.length} 条待审记忆
                            </Text>
                            <Space size={8}>
                              <Button
                                size="small"
                                disabled={activeIdx <= 0}
                                onClick={() => setSelectedInboxUid(inbox[activeIdx - 1].uid)}
                              >
                                上一条
                              </Button>
                              <Button
                                size="small"
                                disabled={activeIdx < 0 || activeIdx >= inbox.length - 1}
                                onClick={() => setSelectedInboxUid(inbox[activeIdx + 1].uid)}
                              >
                                下一条
                              </Button>
                            </Space>
                          </div>
                        </Card>
                        );
                      })()}
                    </Col>
                  </Row>
                )}
              </div>
            )}

            {/* ==================== 3. 工具与动态 ==================== */}
            {tab === 'tools' && (
              <div key="tools" className="page-enter">
                <div className={`hero-ant ${blockTheme}`}>
                  <Row gutter={[20, 16]} align="middle">
                    <Col xs={24} lg={13}>
                      <Title level={3} style={{ margin: '0 0 6px' }}>跨工具共享你的工程记忆</Title>
                      <Text type="secondary" style={{ display: 'block', marginBottom: 16 }}>
                        一键接入本机 OpenCode、Codex CLI、Claude Code、CodeAgentCLI 等 AI 编程工具，写代码时自动注入历史避坑经验。
                      </Text>
                      <Space>
                        <Button
                          type="primary"
                          icon={<Sparkles size={14} />}
                          onClick={() => {
                            setTab('inbox');
                            scanIntoInbox();
                          }}
                        >
                          扫描本机历史
                        </Button>
                        <Button icon={<RefreshCw size={14} />} onClick={loadToolsAndActivity}>
                          刷新检测
                        </Button>
                      </Space>
                    </Col>
                    <Col xs={24} lg={11}>
                      <Row gutter={12}>
                        <Col span={8}>
                          <Card size="small" style={{ height: '100%' }}>
                            <Statistic title={<span style={{ whiteSpace: 'nowrap' }}>已接入</span>} value={connectedCount} suffix="款" />
                          </Card>
                        </Col>
                        <Col span={8}>
                          <Card size="small" style={{ height: '100%' }}>
                            <Statistic title={<span style={{ whiteSpace: 'nowrap' }}>沉淀记忆</span>} value={memories.length} suffix="条" />
                          </Card>
                        </Col>
                        <Col span={8}>
                          <Card size="small" style={{ height: '100%' }}>
                            <Statistic title={<span style={{ whiteSpace: 'nowrap' }}>覆盖项目</span>} value={repoGroups.repos.length} suffix="个" />
                          </Card>
                        </Col>
                      </Row>
                    </Col>
                  </Row>
                </div>

                <Row gutter={[16, 16]} style={{ marginBottom: 20 }}>
                  {(toolsData?.tools || []).map((t: any) => {
                    const b = TOOL_BRAND[t.id] || { abbr: 'AI', bg: '#6c5ce7', color: '#fff' };
                    return (
                      <Col xs={24} md={12} xl={8} key={t.id}>
                        <Card
                          size="small"
                          style={{
                            height: '100%',
                            borderColor: t.connected ? '#10b981' : undefined,
                          }}
                          styles={{ body: { display: 'flex', flexDirection: 'column', justifyContent: 'space-between', height: '100%', gap: 14, padding: 16 } }}
                        >
                          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: 10 }}>
                            <Space size={11} align="start">
                              <Avatar shape="square" size={38} style={{ backgroundColor: b.bg, color: b.color, fontWeight: 700, borderRadius: 10 }}>
                                {b.abbr}
                              </Avatar>
                              <div>
                                <div style={{ fontWeight: 600, fontSize: 14.5 }}>{t.name}</div>
                                <Text type="secondary" style={{ fontSize: 12 }}>{t.mode}</Text>
                              </div>
                            </Space>
                            {t.connected ? (
                              <Badge status="success" text={<Text style={{ fontSize: 12, color: '#10b981' }}>已接入</Text>} />
                            ) : t.installed ? (
                              <Badge status="processing" text={<Text style={{ fontSize: 12 }}>已安装</Text>} />
                            ) : (
                              <Badge status="default" text={<Text type="secondary" style={{ fontSize: 12 }}>未安装</Text>} />
                            )}
                          </div>

                          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', paddingTop: 10, borderTop: `1px solid ${borderColor}` }}>
                            <Tooltip title={t.configPath}>
                              <Text type="secondary" ellipsis style={{ maxWidth: 170, fontSize: 11.5 }}>
                                {t.configPath}
                              </Text>
                            </Tooltip>
                            <Button
                              size="small"
                              type={t.connected ? 'default' : 'primary'}
                              loading={connectingId === t.id}
                              onClick={() => handleConnectTool(t.id, t.name)}
                            >
                              {t.connected ? '重新写入' : '一键接入'}
                            </Button>
                          </div>
                        </Card>
                      </Col>
                    );
                  })}
                </Row>

                <Card size="small" style={{ marginBottom: 20 }}>
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 10 }}>
                    <div>
                      <Text strong>通用透明代理（适配任意 OpenAI / Anthropic 客户端）</Text>
                      <div>
                        <Text type="secondary" style={{ fontSize: 12.5 }}>
                          将客户端 Base URL 指向{' '}
                          <Text code copyable>{toolsData?.proxyUrl || 'http://127.0.0.1:3721/proxy/v1'}</Text>{' '}
                          即可免插件自动注入记忆
                        </Text>
                      </div>
                    </div>
                  </div>
                </Card>

                <Card
                  title={
                    <Space size={7}>
                      <Activity size={16} style={{ color: '#6c5ce7' }} />
                      <span>最近记忆动态</span>
                    </Space>
                  }
                >
                  {(activity?.recentMemories || []).length === 0 ? (
                    <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="暂无动态" />
                  ) : (
                    <Timeline
                      items={(activity?.recentMemories || []).slice(0, 8).map((item: any) => ({
                        color: item.kind === 'reused' ? 'green' : 'purple',
                        children: (
                          <div
                            style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', cursor: 'pointer', gap: 12 }}
                            onClick={() => {
                              setTab('memories');
                              openDrawer(item.id, 'read');
                            }}
                          >
                            <Space size={6} wrap>
                              <Tag bordered={false} color={item.kind === 'reused' ? 'green' : 'purple'}>
                                {item.kind === 'reused' ? `复用 ${item.hitCount} 次` : '新沉淀'}
                              </Tag>
                              {item.repoId && <Tag bordered={false} color="blue">{item.repoId}</Tag>}
                              <Text strong><RichText text={item.title} /></Text>
                            </Space>
                            <Text type="secondary" style={{ fontSize: 12, flexShrink: 0 }}>
                              {String(item.updatedAt || '').slice(0, 16).replace('T', ' ')}
                            </Text>
                          </div>
                        ),
                      }))}
                    />
                  )}
                </Card>
              </div>
            )}

            {/* ==================== 4. 系统设置 ==================== */}
            {tab === 'settings' && (
              <div key="settings" className="page-enter" style={{ maxWidth: 860 }}>
                <Title level={4} style={{ margin: '0 0 14px' }}>系统设置</Title>
                <Card>
                  <Tabs
                    activeKey={settingsTab}
                    onChange={setSettingsTab}
                    items={[
                      {
                        key: 'llm',
                        label: <Space size={6}><Bot size={14} />精炼大模型</Space>,
                        children: (
                          <Space direction="vertical" style={{ width: '100%' }} size={16}>
                            <Alert
                              type="info"
                              showIcon
                              message="接入本机 Ollama 或任意 OpenAI 兼容模型（DeepSeek / Qwen / GPT）后，提炼质量会从规则摘录跃升为大模型深度复盘。"
                            />
                            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
                              <div>
                                <Text strong>启用大模型精炼</Text>
                                <div><Text type="secondary" style={{ fontSize: 12 }}>关闭或异常时自动回退至本地离线规则引擎</Text></div>
                              </div>
                              <Switch checked={llmEnabled} onChange={setLlmEnabled} checkedChildren="开启" unCheckedChildren="关闭" />
                            </div>
                            <Row gutter={14}>
                              <Col xs={24} md={12}>
                                <Text type="secondary" style={{ fontSize: 12 }}>接口地址（OpenAI 兼容 /v1）</Text>
                                <Input style={{ marginTop: 4 }} value={llmBaseUrl} onChange={(e) => setLlmBaseUrl(e.target.value)} placeholder="http://127.0.0.1:11434/v1" />
                              </Col>
                              <Col xs={24} md={12}>
                                <Text type="secondary" style={{ fontSize: 12 }}>模型名称</Text>
                                <Input style={{ marginTop: 4 }} value={llmModel} onChange={(e) => setLlmModel(e.target.value)} placeholder="qwen2.5-coder:7b / deepseek-chat" />
                              </Col>
                            </Row>
                            <div>
                              <Text type="secondary" style={{ fontSize: 12 }}>API Key（本机 Ollama 可留空）{llmHasKey ? ' · 已保存' : ''}</Text>
                              <Input.Password
                                style={{ marginTop: 4 }}
                                value={llmApiKey}
                                onChange={(e) => setLlmApiKey(e.target.value)}
                                placeholder={llmHasKey ? '已保存（留空保持不变）' : 'sk-...'}
                              />
                            </div>
                            <Space>
                              <Button type="primary" icon={<Check size={14} />} onClick={saveLlmConfig}>保存配置</Button>
                              <Button loading={llmTesting} onClick={testLlmConfig}>测试大模型连通性</Button>
                            </Space>
                            {llmTestResult && (
                              <Alert
                                type={llmTestResult.ok ? 'success' : 'error'}
                                showIcon
                                message={
                                  llmTestResult.ok
                                    ? `连接成功 · 延迟 ${llmTestResult.latencyMs?.toFixed(0)}ms · 返回：${llmTestResult.reply}`
                                    : `连接失败：${llmTestResult.error}`
                                }
                              />
                            )}
                          </Space>
                        ),
                      },
                      {
                        key: 'model',
                        label: <Space size={6}><Cpu size={14} />语义搜索</Space>,
                        children: (
                          <Space direction="vertical" style={{ width: '100%' }} size={16}>
                            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
                              <div>
                                <Text strong>开启语义向量检索</Text>
                                <div><Text type="secondary" style={{ fontSize: 12 }}>关闭后仅使用 FTS5 关键词 + 精确匹配，极致省资源</Text></div>
                              </div>
                              <Switch checked={embEnabled} onChange={setEmbEnabled} />
                            </div>
                            <Row gutter={14}>
                              <Col xs={24} md={12}>
                                <Text type="secondary" style={{ fontSize: 12 }}>向量模型来源</Text>
                                <Select
                                  style={{ width: '100%', marginTop: 4 }}
                                  value={embProvider}
                                  onChange={(p) => {
                                    setEmbProvider(p);
                                    if (p === 'builtin') setEmbDim(256);
                                    if (p === 'onnx') { setEmbModel('bge-small-zh-v1.5'); setEmbDim(512); }
                                    if (p === 'local-http') { setEmbModel('bge-m3'); setEmbDim(1024); }
                                  }}
                                  options={[
                                    { value: 'builtin', label: '内置轻量向量（零依赖，默认）' },
                                    { value: 'onnx', label: '离线 ONNX 小模型（BGE-small-zh）' },
                                    { value: 'local-http', label: '本机 Ollama / vLLM 服务' },
                                  ]}
                                />
                              </Col>
                              <Col xs={12} md={6}>
                                <Text type="secondary" style={{ fontSize: 12 }}>向量维度</Text>
                                <InputNumber style={{ width: '100%', marginTop: 4 }} value={embDim} onChange={(v) => setEmbDim(v || 256)} />
                              </Col>
                              <Col xs={12} md={6}>
                                <Text type="secondary" style={{ fontSize: 12 }}>空闲卸载（秒）</Text>
                                <InputNumber style={{ width: '100%', marginTop: 4 }} value={embIdle} onChange={(v) => setEmbIdle(v || 600)} />
                              </Col>
                            </Row>
                            {embProvider === 'local-http' && (
                              <Row gutter={14}>
                                <Col span={12}><Input value={embBaseUrl} onChange={(e) => setEmbBaseUrl(e.target.value)} addonBefore="地址" /></Col>
                                <Col span={12}><Input value={embModel} onChange={(e) => setEmbModel(e.target.value)} addonBefore="模型" /></Col>
                              </Row>
                            )}
                            {embProvider === 'onnx' && (
                              <Row gutter={14}>
                                <Col span={12}><Input value={embModelDir} onChange={(e) => setEmbModelDir(e.target.value)} addonBefore="目录" /></Col>
                                <Col span={12}><Input value={embModel} onChange={(e) => setEmbModel(e.target.value)} addonBefore="标识" /></Col>
                              </Row>
                            )}
                            <Space>
                              <Button type="primary" onClick={saveEmbeddingConfig}>保存并热生效</Button>
                              <Button onClick={async () => setEmbTestResult(await api('/embedding/test', { method: 'POST', body: JSON.stringify({}) }))}>测试速度</Button>
                              <Button
                                onClick={async () => {
                                  const r = await api<any>('/index/rebuild', { method: 'POST' });
                                  message.success(`已重建 ${r.rebuilt} 条记忆向量索引`);
                                  loadEmbedding();
                                }}
                              >
                                重建索引
                              </Button>
                            </Space>
                            {embTestResult && (
                              <Alert
                                type={embTestResult.ok ? 'success' : 'error'}
                                message={
                                  embTestResult.ok
                                    ? `推理正常 · ${embTestResult.dimension} 维 · 耗时 ${embTestResult.latencyMs?.toFixed(2)}ms`
                                    : `推理失败：${embTestResult.error}`
                                }
                              />
                            )}
                            {embStatus && <Text type="secondary">已索引向量：{embStatus.indexedVectors ?? 0} 条 · 命名空间：{embStatus.worker?.namespace}</Text>}
                          </Space>
                        ),
                      },
                      {
                        key: 'share',
                        label: <Space size={6}><Share2 size={14} />团队分享</Space>,
                        children: (
                          <Space direction="vertical" style={{ width: '100%' }} size={14}>
                            <Text type="secondary">将个人验证过的经验自动脱敏（清理密钥、邮箱、内网 IP）后提交至团队或仓库共享池。</Text>
                            <Space.Compact style={{ width: '100%' }}>
                              <Input value={promId} onChange={(e) => setPromId(e.target.value)} placeholder="记忆 ID（可从记忆详情抽屉一键带入）" />
                              <Select
                                value={promTarget}
                                onChange={(v) => setPromTarget(v)}
                                style={{ width: 150 }}
                                options={[
                                  { value: 'L2-Repo', label: '仓库共享池' },
                                  { value: 'L2-Team', label: '团队共享池' },
                                ]}
                              />
                              <Button onClick={async () => setPromPreview(await api('/promotions/preview', { method: 'POST', body: JSON.stringify({ memoryId: promId.trim(), targetPool: promTarget }) }))}>
                                脱敏检查
                              </Button>
                              <Button
                                type="primary"
                                onClick={async () => {
                                  await api('/promotions', { method: 'POST', body: JSON.stringify({ memoryId: promId.trim(), targetPool: promTarget }) });
                                  message.success('已提交分享申请');
                                  loadPromotions();
                                }}
                              >
                                确认分享
                              </Button>
                            </Space.Compact>
                            {promPreview && (
                              <Alert
                                type={promPreview.report?.eligible ? 'success' : 'warning'}
                                message={promPreview.report?.eligible ? '满足分享门禁条件' : '尚不满足分享条件'}
                                description={(promPreview.report?.reasons || []).join('；')}
                              />
                            )}
                            {promotions.length > 0 && <Text type="secondary">历史分享记录：{promotions.length} 条</Text>}
                          </Space>
                        ),
                      },
                      {
                        key: 'privacy',
                        label: <Space size={6}><ShieldCheck size={14} />备份与诊断</Space>,
                        children: (
                          <Space direction="vertical" style={{ width: '100%' }} size={16}>
                            <div>
                              <Text strong style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 6 }}>
                                <Database size={15} /> 本地数据主权与备份
                              </Text>
                              <Text type="secondary" style={{ display: 'block', marginBottom: 12 }}>
                                所有原始会话和个人记忆默认只存储在你的本机 SQLite（{dashboard ? `${(dashboard.stats.dbSizeBytes / 1024).toFixed(1)} KB` : '-'}），绝不自动上传。
                              </Text>
                              <Space>
                                <Button
                                  type="primary"
                                  icon={<Download size={14} />}
                                  onClick={async () => {
                                    const data = await api('/privacy/export');
                                    const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
                                    const a = document.createElement('a');
                                    a.href = URL.createObjectURL(blob);
                                    a.download = 'memoria-export.json';
                                    a.click();
                                    message.success('已导出 JSON 备份');
                                  }}
                                >
                                  导出全部记忆 (JSON)
                                </Button>
                                <Popconfirm
                                  title="确定清理 30 天前的临时事件日志？"
                                  onConfirm={async () => {
                                    const r = await api<any>('/privacy/purge-events', { method: 'POST', body: JSON.stringify({ olderThanDays: 30 }) });
                                    message.success(`已清理 ${r.deleted} 条旧日志`);
                                  }}
                                >
                                  <Button danger icon={<Trash2 size={14} />}>清理 30 天前临时日志</Button>
                                </Popconfirm>
                              </Space>
                            </div>

                            <Collapse
                              items={[
                                {
                                  key: 'diag',
                                  label: <Space size={6}><Wrench size={14} />高级：检索命中诊断（开发者排错用）</Space>,
                                  children: (
                                    <Space direction="vertical" style={{ width: '100%' }} size={10}>
                                      <Space.Compact style={{ width: '100%' }}>
                                        <Input value={diagQuery} onChange={(e) => setDiagQuery(e.target.value)} placeholder="输入测试问题..." />
                                        <Select
                                          value={diagRepo}
                                          onChange={setDiagRepo}
                                          style={{ width: 170 }}
                                          options={[
                                            { value: '', label: '不限定项目' },
                                            ...repoGroups.repos.map(([repo]) => ({ value: repo, label: repo })),
                                          ]}
                                        />
                                        <Button type="primary" onClick={runDiagSearch}>诊断</Button>
                                      </Space.Compact>
                                      {diagResult && (
                                        <div>
                                          <Text type="secondary">
                                            耗时 {diagResult.latencyMs?.toFixed(1)}ms · 命中 {diagResult.items?.length || 0} 条 · 过滤 {diagResult.filtered?.length || 0} 条
                                          </Text>
                                          {(diagResult.filtered || []).map((f: any, idx: number) => (
                                            <div key={idx} style={{ marginTop: 4, fontSize: 12.5 }}>
                                              <Tag>{f.stage}</Tag> {f.title} — <Text type="secondary">{f.reason}</Text>
                                            </div>
                                          ))}
                                        </div>
                                      )}
                                    </Space>
                                  ),
                                },
                              ]}
                            />
                          </Space>
                        ),
                      },
                    ]}
                  />
                </Card>
              </div>
            )}
          </div>
        </Content>
      </Layout>

      {/* ==================== 记忆详情 / 编辑 / 证据大抽屉（AntD Drawer + Tabs + Timeline） ==================== */}
      <Drawer
        open={!!drawerMemId && !!drawerData?.memory}
        onClose={closeDrawer}
        width={620}
        title={
          drawerData?.memory && (
            <Space size={6} wrap>
              <Tag bordered={false} color={drawerData.memory.scope?.repoId ? 'blue' : 'purple'}>
                {drawerData.memory.scope?.repoId || '个人通用'}
              </Tag>
              <Tag bordered={false} color={(TYPE_META[drawerData.memory.memoryType] || { color: 'default' }).color}>
                {(TYPE_META[drawerData.memory.memoryType] || { label: drawerData.memory.memoryType }).label}
              </Tag>
              <Text type="secondary" style={{ fontSize: 12 }}>
                {TRUST_LABEL[drawerData.memory.trust] || drawerData.memory.trust} · v{drawerData.memory.version}
              </Text>
            </Space>
          )
        }
        extra={
          drawerData?.memory && (
            <Space>
              <Button
                size="small"
                type="primary"
                ghost
                icon={<Sparkles size={13} />}
                loading={refiningId === drawerData.memory.id}
                onClick={() => handleRefineMemory(drawerData.memory.id)}
              >
                AI 精炼重写
              </Button>
              <Button size="small" icon={<FileCode2 size={13} />} onClick={() => generateSkill(drawerData.memory.id)}>
                导出 Skill
              </Button>
              <Popconfirm title="确定删除这条记忆？" onConfirm={() => handleDelete(drawerData.memory.id)}>
                <Button size="small" danger icon={<Trash2 size={13} />} />
              </Popconfirm>
            </Space>
          )
        }
      >
        {drawerData?.memory && (
          <Tabs
            activeKey={drawerTab}
            onChange={setDrawerTab}
            items={[
              {
                key: 'read',
                label: '详情阅读',
                children: (
                  <Space direction="vertical" style={{ width: '100%' }} size={14}>
                    <Title level={5} style={{ margin: 0 }}>{drawerData.memory.title}</Title>
                    {drawerData.memory.problem && (
                      <div className={`detail-block ${blockTheme} b-problem`}>
                        <span className="detail-block-label">场景 / 问题</span>
                        <RichText text={drawerData.memory.problem} />
                      </div>
                    )}
                    {drawerData.memory.rootCause && (
                      <div className={`detail-block ${blockTheme} b-root`}>
                        <span className="detail-block-label">根因分析</span>
                        <RichText text={drawerData.memory.rootCause} />
                      </div>
                    )}
                    {drawerData.memory.solution && (
                      <div className={`detail-block ${blockTheme} b-solution`}>
                        <span className="detail-block-label">结论 / 解法</span>
                        <RichText text={drawerData.memory.solution} />
                      </div>
                    )}
                    {drawerData.memory.antiPattern && (
                      <div className={`detail-block ${blockTheme} b-anti`}>
                        <span className="detail-block-label">避坑提醒</span>
                        <RichText text={drawerData.memory.antiPattern} />
                      </div>
                    )}
                    <Divider style={{ margin: '8px 0' }} />
                    <Space wrap>
                      <Button icon={<ThumbsUp size={13} />} onClick={() => handleFeedback(drawerData.memory.id, true)}>
                        有用 ({drawerData.memory.positiveFeedback || 0})
                      </Button>
                      <Button icon={<ThumbsDown size={13} />} onClick={() => handleFeedback(drawerData.memory.id, false)}>
                        无用 ({drawerData.memory.negativeFeedback || 0})
                      </Button>
                      <Button icon={<Pencil size={13} />} onClick={() => setDrawerTab('edit')}>
                        编辑内容
                      </Button>
                      <Button
                        icon={<Share2 size={13} />}
                        onClick={() => {
                          setPromId(drawerData.memory.id);
                          setPromTarget(drawerData.memory.scope?.repoId ? 'L2-Repo' : 'L2-Team');
                          closeDrawer();
                          setSettingsTab('share');
                          setTab('settings');
                        }}
                      >
                        分享给团队
                      </Button>
                    </Space>
                  </Space>
                ),
              },
              {
                key: 'edit',
                label: '在线编辑',
                children: (
                  <Space direction="vertical" style={{ width: '100%' }} size={12}>
                    <div>
                      <Text type="secondary" style={{ fontSize: 12 }}>标题</Text>
                      <Input style={{ marginTop: 4 }} value={editTitle} onChange={(e) => setEditTitle(e.target.value)} />
                    </div>
                    <div>
                      <Text type="secondary" style={{ fontSize: 12 }}>场景 / 问题</Text>
                      <Input.TextArea style={{ marginTop: 4 }} rows={3} value={editProblem} onChange={(e) => setEditProblem(e.target.value)} />
                    </div>
                    <div>
                      <Text type="secondary" style={{ fontSize: 12 }}>根因分析（可选）</Text>
                      <Input style={{ marginTop: 4 }} value={editRootCause} onChange={(e) => setEditRootCause(e.target.value)} />
                    </div>
                    <div>
                      <Text type="secondary" style={{ fontSize: 12 }}>结论 / 解法</Text>
                      <Input.TextArea style={{ marginTop: 4 }} rows={4} value={editSolution} onChange={(e) => setEditSolution(e.target.value)} />
                    </div>
                    <div>
                      <Text type="secondary" style={{ fontSize: 12 }}>避坑提醒（可选）</Text>
                      <Input style={{ marginTop: 4 }} value={editAnti} onChange={(e) => setEditAnti(e.target.value)} />
                    </div>
                    <Button type="primary" icon={<Check size={14} />} onClick={() => saveEdit(drawerData.memory.id)}>
                      保存修改
                    </Button>
                  </Space>
                ),
              },
              {
                key: 'history',
                label: `证据与版本 (${(drawerData.evidence?.length || 0) + (drawerData.versions?.length || 0)})`,
                children: (
                  <Space direction="vertical" style={{ width: '100%' }} size={18}>
                    <div>
                      <Text strong style={{ display: 'block', marginBottom: 8 }}>补充工程验证证据</Text>
                      <Space.Compact style={{ width: '100%' }}>
                        <Select
                          value={evType}
                          onChange={setEvType}
                          style={{ width: 100 }}
                          options={[
                            { value: 'CI', label: 'CI' },
                            { value: 'PR', label: 'PR' },
                            { value: 'REVIEW', label: 'Review' },
                            { value: 'DTS', label: '缺陷单' },
                          ]}
                        />
                        <Input value={evSourceId} onChange={(e) => setEvSourceId(e.target.value)} placeholder="编号如 PR-128" style={{ width: 140 }} />
                        <Input value={evSummary} onChange={(e) => setEvSummary(e.target.value)} placeholder="说明" />
                        <Button type="primary" onClick={() => submitEvidence(drawerData.memory.id)}>添加</Button>
                      </Space.Compact>
                      <div style={{ marginTop: 12 }}>
                        {(drawerData.evidence || []).length === 0 ? (
                          <Text type="secondary" style={{ fontSize: 12.5 }}>暂无验证记录</Text>
                        ) : (
                          (drawerData.evidence || []).map((ev: any) => (
                            <div key={ev.id} style={{ marginBottom: 6 }}>
                              <Tag color="green">{ev.sourceType}</Tag> <Text strong>{ev.sourceId}</Text> <Text type="secondary">{ev.summary}</Text>
                            </div>
                          ))
                        )}
                      </div>
                    </div>

                    <div>
                      <Text strong style={{ display: 'block', marginBottom: 12 }}>版本演进时间线</Text>
                      <Timeline
                        items={(drawerData.versions || []).map((v: any) => ({
                          color: 'purple',
                          children: (
                            <div>
                              <Tag color="purple">v{v.version}</Tag> <Text>{v.body?.title || drawerData.memory.title}</Text>
                              <div><Text type="secondary" style={{ fontSize: 11.5 }}>{String(v.changedAt || '').slice(0, 19).replace('T', ' ')}</Text></div>
                            </div>
                          ),
                        }))}
                      />
                    </div>
                  </Space>
                ),
              },
            ]}
          />
        )}
      </Drawer>

      {/* 手动新建记忆弹窗 */}
      <Modal
        open={createModalOpen}
        onCancel={() => setCreateModalOpen(false)}
        onOk={handleCreate}
        okText="保存记忆"
        title="手动记录一条工程经验"
        width={600}
      >
        <Space direction="vertical" style={{ width: '100%', marginTop: 10 }} size={12}>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="一句话标题（如：Windows 下 subprocess 调 opencode 需用 shutil.which）" />
          <Row gutter={12}>
            <Col span={12}>
              <Input value={repoId} onChange={(e) => setRepoId(e.target.value)} placeholder="所属项目（留空表示通用）" />
            </Col>
            <Col span={12}>
              <Select
                style={{ width: '100%' }}
                value={memoryType}
                onChange={setMemoryType}
                options={[
                  { value: 'EXPERIENCE', label: '经验总结' },
                  { value: 'TROUBLESHOOTING', label: '排障避坑' },
                  { value: 'CONSTRAINT', label: '强制规范' },
                  { value: 'CONVENTION', label: '团队约定' },
                  { value: 'PREFERENCE', label: '个人偏好' },
                ]}
              />
            </Col>
          </Row>
          <Input value={errorCodes} onChange={(e) => setErrorCodes(e.target.value)} placeholder="关联报错码（可选，逗号分隔）" />
          <Input.TextArea rows={3} value={problem} onChange={(e) => setProblem(e.target.value)} placeholder="遇到了什么问题 / 适用场景？" />
          <Input.TextArea rows={4} value={solution} onChange={(e) => setSolution(e.target.value)} placeholder="最终解法 / 下次该怎么做？" />
        </Space>
      </Modal>

      {/* 手动粘贴提炼弹窗 */}
      <Modal
        open={pasteModalOpen}
        onCancel={() => setPasteModalOpen(false)}
        onOk={extractPasteToInbox}
        okText="提炼到收件箱"
        title="粘贴一段对话或排障日志"
        width={640}
      >
        <Space direction="vertical" style={{ width: '100%', marginTop: 10 }} size={12}>
          <Row gutter={12}>
            <Col span={12}><Input value={retroName} onChange={(e) => setRetroName(e.target.value)} placeholder="标题（可选）" /></Col>
            <Col span={12}><Input value={retroRepo} onChange={(e) => setRetroRepo(e.target.value)} placeholder="所属项目（可选）" /></Col>
          </Row>
          <Input.TextArea
            rows={7}
            value={retroContent}
            onChange={(e) => setRetroContent(e.target.value)}
            placeholder="把任意聊天记录、终端报错和解决过程粘贴到这里..."
          />
        </Space>
      </Modal>

      {/* 导出预览弹窗（SKILL.md / AGENTS.md） */}
      <Modal
        open={!!exportPreview}
        onCancel={() => setExportPreview(null)}
        title={
          <Space size={8}>
            <FileCode2 size={17} style={{ color: '#f59e0b' }} />
            <span>{exportPreview?.title}</span>
          </Space>
        }
        width={820}
        footer={[
          <Button
            key="copy"
            icon={<Copy size={14} />}
            onClick={() => {
              if (!exportPreview) return;
              navigator.clipboard.writeText(exportPreview.markdown);
              message.success('已复制到剪贴板');
            }}
          >
            复制内容
          </Button>,
          <Button
            key="dl"
            type="primary"
            icon={<Download size={14} />}
            onClick={() => {
              if (!exportPreview) return;
              const blob = new Blob([exportPreview.markdown], { type: 'text/markdown' });
              const a = document.createElement('a');
              a.href = URL.createObjectURL(blob);
              a.download = exportPreview.filename;
              a.click();
              message.success(`已下载 ${exportPreview.filename}`);
            }}
          >
            下载 {exportPreview?.filename}
          </Button>,
        ]}
      >
        <pre className={`code-viewer ${blockTheme}`}>{exportPreview?.markdown}</pre>
      </Modal>
    </Layout>
  );
}

function splitCsv(s: string): string[] {
  return s.split(',').map((x) => x.trim()).filter(Boolean);
}
