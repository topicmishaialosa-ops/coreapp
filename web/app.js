const $ = (id) => document.getElementById(id);

let busy = false;
let currentTab = 'brom';
let lastSearchId = 0;

function esc(value) {
  return String(value)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function switchTab(name) {
  currentTab = name;
  document.querySelectorAll('.tab').forEach((tab) => {
    tab.classList.toggle('active', tab.dataset.tab === name);
  });
  document.querySelectorAll('.panel').forEach((panel) => {
    panel.classList.toggle('active', panel.id === 'tab-' + name);
  });
}

function render(state) {
  $('stC').textContent = state.c_ready ? 'активна' : 'нет';
  $('stBackend').textContent = state.backend || 'не найден';
  $('stOps').textContent = state.ops;
  $('consoleStatus').textContent = state.started ? 'ядро запущено' : 'ядро остановлено';

  const logs = $('logs');
  logs.innerHTML = state.log
    .map((line) => {
      const cls = esc(line.tag).replace(/[^a-z0-9_-]/gi, '');
      return `<div><span class="tag ${cls}">[${esc(line.tag)}]</span> ${esc(line.text)}</div>`;
    })
    .join('');
  logs.scrollTop = logs.scrollHeight;
  maybeOpenSearch(state.boot_search);
}

async function request(path, options) {
  const response = await fetch(path, options);
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  return response.json();
}

async function refresh() {
  try {
    render(await request('/api/state'));
  } catch (error) {
    console.error(error);
  }
}

async function exec(command) {
  if (!command || !command.trim() || busy) return;
  busy = true;
  const started = performance.now();
  try {
    const state = await request('/api/exec', { method: 'POST', body: command });
    const ms = performance.now() - started;
    $('stLatency').textContent = ms < 10 ? ms.toFixed(1) : Math.round(ms);
    render(state);
  } catch (error) {
    const logs = $('logs');
    logs.innerHTML += `<div><span class="tag error">[error]</span> ${esc(error.message)}</div>`;
    logs.scrollTop = logs.scrollHeight;
  } finally {
    busy = false;
  }
}

function sendCommand() {
  const input = $('cmdInput');
  const value = input.value;
  if (!value.trim()) return;
  input.value = '';
  exec(value);
}

function payloadFindDir() {
  const dir = window.prompt('Каталог для поиска payload:');
  if (dir && dir.trim()) exec('payload find "' + dir.trim() + '"');
}

function payloadLoad() {
  const path = window.prompt('Путь к payload / DA-файлу:');
  if (path && path.trim()) exec('payload load "' + path.trim() + '"');
}

function mtkCustom() {
  const input = $('mtkArgs');
  const args = input.value.trim();
  if (!args) return;
  input.value = '';
  exec('mtk ' + args);
}

function bootSearch(mode) {
  const label = mode === 'general' ? 'общий' : 'точный';
  const model = window.prompt('Модель телефона (' + label + ' поиск boot.img):');
  if (!model || !model.trim()) return;
  const arg = model.trim().replaceAll('"', '\\"');
  exec('boot-search --' + mode + ' "' + arg + '"');
}

function maybeOpenSearch(search) {
  if (!search) {
    lastSearchId = 0;
    closeSearch();
    return;
  }
  if (search.id !== lastSearchId) {
    lastSearchId = search.id;
    openSearch(search);
  }
}

function openSearch(search) {
  $('searchTitle').textContent = 'boot.img — ' + search.query;
  $('searchMode').textContent = search.mode + ' · ' + search.results.length + ' результатов';
  $('searchList').innerHTML = search.results
    .map((result, index) => {
      const badge = result.direct ? 'IMG' : result.download ? 'FILE' : 'LINK';
      const badgeClass = result.direct
        ? 'search-badge img'
        : result.download
          ? 'search-badge file'
          : 'search-badge';
      const download = result.download
        ? '<a class="search-download" href="' + esc(result.url) + '" target="_blank" rel="noopener noreferrer">Скачать</a>'
        : '';
      const snippet = result.snippet
        ? '<div class="search-snippet">' + esc(result.snippet) + '</div>'
        : '';
      return (
        '<div class="search-item">' +
        '<div class="search-line">' +
        '<span class="' + badgeClass + '">' + badge + '</span>' +
        '<a class="search-title" href="' + esc(result.url) + '" target="_blank" rel="noopener noreferrer">' +
        (index + 1) + '. ' + esc(result.title) +
        '</a>' +
        download +
        '</div>' +
        '<div class="search-url">' + esc(result.url) + '</div>' +
        snippet +
        '</div>'
      );
    })
    .join('');
  $('searchModal').classList.add('open');
}

function closeSearch() {
  $('searchModal').classList.remove('open');
}

function bootFix(execute) {
  const path = window.prompt('Путь к stock boot.img на сервере:');
  if (!path || !path.trim()) return;
  const arg = path.trim().replaceAll('"', '\\"');
  const cmd = 'anti-bootloop boot "' + arg + '"' + (execute ? ' confirm' : '');
  if (!execute || window.confirm('Записать boot.img в раздел boot? Текущий boot будет сохранён в coreapp-backups.')) {
    exec(cmd);
  }
}

function antiBootloop() {
  const ok = window.confirm(
    'Антибутлуп: отключить dm-verity и стереть userdata/metadata/md_udc/cache?\n' +
      'Все данные будут потеряны без возможности восстановления.'
  );
  if (ok) exec('anti-bootloop confirm');
}

function exportLog() {
  window.location.href = '/api/export';
}

document.querySelectorAll('.tab').forEach((tab) => {
  tab.addEventListener('click', () => switchTab(tab.dataset.tab));
});

$('cmdInput').addEventListener('keydown', (event) => {
  if (event.key === 'Enter') sendCommand();
});

$('mtkArgs').addEventListener('keydown', (event) => {
  if (event.key === 'Enter') mtkCustom();
});

$('searchClose').addEventListener('click', closeSearch);
$('searchModal').addEventListener('click', (event) => {
  if (event.target.id === 'searchModal') closeSearch();
});
document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') closeSearch();
});

refresh();
setInterval(refresh, 5000);
