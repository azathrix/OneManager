#!/usr/bin/env node
/**
 * OneManager 本地调试 MCP Server（零外部依赖，支持标准 stdio MCP 与 `--call` 命令行直调）。
 * 连接到 OneManager 进程内仅监听 127.0.0.1 的本地调试桥接服务（默认 http://127.0.0.1:17420）。
 *
 * 编辑器 MCP 配置示例：
 * {
 *   "mcpServers": {
 *     "onemanager-debug": {
 *       "command": "node",
 *       "args": ["e:/Projects/OneManager/scripts/om-debug-mcp.mjs"]
 *     }
 *   }
 * }
 */

import { createInterface } from 'node:readline';

const BASE_URL = (process.env.OM_DEBUG_URL || 'http://127.0.0.1:17420').replace(/\/+$/, '');

async function callBridge(method, params = {}) {
  const res = await fetch(`${BASE_URL}/rpc`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ method, params }),
  });
  if (!res.ok) {
    throw new Error(`HTTP ${res.status}: ${await res.text()}`);
  }
  const data = await res.json();
  if (!data.ok) {
    throw new Error(data.error || '调试桥接返回未知错误');
  }
  return data.result;
}

const TOOLS = [
  {
    name: 'om_status',
    description: '查看 OneManager 本地调试桥接状态、版本、热加载目录覆盖与免领奖开关。',
    inputSchema: { type: 'object', properties: {} },
    rpc: 'status',
  },
  {
    name: 'om_windows',
    description: '列出当前桌面所有可见窗口（hwnd、标题、进程名、客户区宽高）。',
    inputSchema: { type: 'object', properties: {} },
    rpc: 'windows',
  },
  {
    name: 'om_capture',
    description: '静默截取指定游戏窗口画面（支持保存到本地 PNG 文件与可选 UID 遮罩）。',
    inputSchema: {
      type: 'object',
      properties: {
        hwnd: { type: 'integer', description: '目标窗口句柄（与 processName 二选一）' },
        processName: { type: 'string', description: '目标进程名，如 Client-Win64-Shipping.exe' },
        backend: { type: 'string', enum: ['wgc', 'print_window'], default: 'wgc' },
        maskUid: { type: 'boolean', default: false },
        savePath: { type: 'string', description: '保存 PNG 的绝对路径' },
        includeBase64: { type: 'boolean', default: false },
      },
    },
    rpc: 'capture',
  },
  {
    name: 'om_ocr',
    description: '对目标窗口实时抓帧并执行 OCR，返回所有识别文本及归一化坐标。',
    inputSchema: {
      type: 'object',
      properties: {
        hwnd: { type: 'integer' },
        processName: { type: 'string' },
        backend: { type: 'string', enum: ['wgc', 'print_window'], default: 'wgc' },
        box: {
          type: 'object',
          properties: { x: { type: 'number' }, y: { type: 'number' }, w: { type: 'number' }, h: { type: 'number' } },
        },
        colorMask: { type: 'object' },
        digitsOnly: { type: 'boolean', default: false },
      },
    },
    rpc: 'ocr',
  },
  {
    name: 'om_match',
    description: '在目标窗口实时画面上测试指定插件目录 features.json 中的模板匹配结果与分数。',
    inputSchema: {
      type: 'object',
      required: ['packDir', 'featureNames'],
      properties: {
        hwnd: { type: 'integer' },
        processName: { type: 'string' },
        packDir: { type: 'string', description: '本地插件目录，如 e:\\Projects\\OneManager\\plugins-lua\\wuthering-waves' },
        featureNames: { type: 'array', items: { type: 'string' } },
        box: { type: 'object' },
        threshold: { type: 'number' },
        maxResults: { type: 'integer', default: 5 },
      },
    },
    rpc: 'match',
  },
  {
    name: 'om_crop',
    description: '从目标窗口实时画面按归一化矩形裁剪模板 PNG 并保存到指定路径。',
    inputSchema: {
      type: 'object',
      required: ['box', 'savePath'],
      properties: {
        hwnd: { type: 'integer' },
        processName: { type: 'string' },
        box: {
          type: 'object',
          required: ['x', 'y', 'w', 'h'],
          properties: { x: { type: 'number' }, y: { type: 'number' }, w: { type: 'number' }, h: { type: 'number' } },
        },
        savePath: { type: 'string' },
      },
    },
    rpc: 'crop',
  },
  {
    name: 'om_input',
    description: '通过已提权的 OneManager 向目标窗口发送安全键鼠输入（key_press/hold_key/click/hold_mouse/scroll/move）。',
    inputSchema: {
      type: 'object',
      required: ['action'],
      properties: {
        hwnd: { type: 'integer' },
        processName: { type: 'string' },
        backend: { type: 'string', enum: ['window_message', 'foreground_send_input'], default: 'window_message' },
        action: { type: 'string', enum: ['key_press', 'hold_key', 'click', 'hold_mouse', 'scroll', 'move'] },
        key: { type: 'string' },
        ms: { type: 'integer' },
        x: { type: 'number' },
        y: { type: 'number' },
        button: { type: 'string', enum: ['left', 'right', 'middle'], default: 'left' },
        delta: { type: 'integer' },
      },
    },
    rpc: 'input',
  },
  {
    name: 'om_set_override',
    description: '设置/清除本地插件源码热加载目录（改完 Lua 立即生效，无需打包）与调试免领奖开关。',
    inputSchema: {
      type: 'object',
      properties: {
        gameId: { type: 'string', description: '如 wuthering-waves' },
        packDir: { type: 'string', description: '留空则清除热加载覆盖' },
        skipClaimDebug: { type: 'boolean', description: '开启后所有刷取任务自动跳过领奖（0 消耗）' },
      },
    },
    rpc: 'set_override',
  },
  {
    name: 'om_run_lua',
    description: '在已提权的 OneManager 内直接执行任意 Lua 调试片段（可 require 本地 packDir 脚本与素材），返回完整日志与变量。',
    inputSchema: {
      type: 'object',
      required: ['packDir', 'script'],
      properties: {
        packDir: { type: 'string' },
        script: { type: 'string' },
        params: { type: 'object' },
        workspace: { type: 'object' },
        captureBackend: { type: 'string', default: 'wgc' },
        inputBackend: { type: 'string', default: 'window_message' },
        skipClaim: { type: 'boolean', default: true },
        timeoutMs: { type: 'integer', default: 60000 },
      },
    },
    rpc: 'run_lua',
  },
  {
    name: 'om_run_task',
    description: '直接从本地源码目录运行完整插件任务（默认支持 skipClaim 免领奖），返回步骤、完整日志与变量。',
    inputSchema: {
      type: 'object',
      properties: {
        gameId: { type: 'string', default: 'wuthering-waves' },
        packDir: { type: 'string' },
        taskId: { type: 'string', default: 'lua-flow-v2' },
        config: { type: 'object' },
        workspace: { type: 'object' },
        captureBackend: { type: 'string', default: 'wgc' },
        inputBackend: { type: 'string', default: 'window_message' },
        skipClaim: { type: 'boolean', default: true },
        timeoutMs: { type: 'integer', default: 180000 },
      },
    },
    rpc: 'run_task',
  },
  {
    name: 'om_logs',
    description: '拉取 OneManager 最近运行日志（含 GUI 运行与调试桥接运行的所有日志与报错）。',
    inputSchema: {
      type: 'object',
      properties: {
        limit: { type: 'integer', default: 100 },
        level: { type: 'string', enum: ['', 'debug', 'info', 'warn', 'error'] },
        sinceSeq: { type: 'integer', default: 0 },
      },
    },
    rpc: 'logs',
  },
  {
    name: 'om_cancel',
    description: '立即取消正在通过调试桥接运行的 Lua 脚本或任务。',
    inputSchema: { type: 'object', properties: {} },
    rpc: 'cancel',
  },
];

// CLI 直调模式：node scripts/om-debug-mcp.mjs --call status '{}'
if (process.argv[2] === '--call') {
  const method = process.argv[3] || 'status';
  const raw = process.env.OM_RPC_PARAMS || process.argv[4] || '{}';
  try {
    const result = await callBridge(method, JSON.parse(raw));
    console.log(JSON.stringify(result, null, 2));
    process.exit(0);
  } catch (err) {
    console.error('[ERROR]', err.message || String(err));
    process.exit(1);
  }
}

// 标准 MCP JSON-RPC 2.0 over stdio
function send(msg) {
  process.stdout.write(JSON.stringify(msg) + '\n');
}

const rl = createInterface({ input: process.stdin });
rl.on('line', async (line) => {
  const trimmed = line.trim();
  if (!trimmed) return;
  let req;
  try {
    req = JSON.parse(trimmed);
  } catch {
    return;
  }
  const { id, method, params } = req;
  if (method === 'notifications/initialized' || id === undefined) return;

  try {
    if (method === 'initialize') {
      send({
        jsonrpc: '2.0',
        id,
        result: {
          protocolVersion: '2024-11-05',
          capabilities: { tools: {} },
          serverInfo: { name: 'onemanager-debug-mcp', version: '0.4.7' },
        },
      });
    } else if (method === 'tools/list') {
      send({
        jsonrpc: '2.0',
        id,
        result: {
          tools: TOOLS.map(({ name, description, inputSchema }) => ({ name, description, inputSchema })),
        },
      });
    } else if (method === 'tools/call') {
      const tool = TOOLS.find((t) => t.name === params?.name);
      if (!tool) {
        send({
          jsonrpc: '2.0',
          id,
          result: { isError: true, content: [{ type: 'text', text: `未知工具：${params?.name}` }] },
        });
        return;
      }
      const result = await callBridge(tool.rpc, params?.arguments || {});
      send({
        jsonrpc: '2.0',
        id,
        result: { content: [{ type: 'text', text: JSON.stringify(result, null, 2) }] },
      });
    } else {
      send({ jsonrpc: '2.0', id, error: { code: -32601, message: `Method not found: ${method}` } });
    }
  } catch (err) {
    send({
      jsonrpc: '2.0',
      id,
      result: { isError: true, content: [{ type: 'text', text: err.message || String(err) }] },
    });
  }
});
