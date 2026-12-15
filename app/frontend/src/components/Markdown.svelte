<script lang="ts">
  /**
   * 通用 Markdown 渲染组件。
   *
   * 解析交给 `marked`（只取 token，不产出 HTML），渲染由 Svelte 模板完成：
   * 所有文本都会被自动转义，不使用 `{@html}`，因此远端 Release Notes /
   * 公告内容不构成注入面。
   *
   * 链接只放行 http(s)：有 `onlink` 时渲染成可点按钮，否则渲染成纯文本样式。
   */
  import { marked, type Token, type Tokens } from 'marked'

  let { source = '', onlink }: { source: string; onlink?: (href: string) => void } = $props()

  const tokens = $derived(marked.lexer(source ?? '', { gfm: true }))

  function safeHref(raw: string | null | undefined): string {
    const href = (raw ?? '').trim()
    return /^https?:\/\//i.test(href) ? href : ''
  }

  function itemInlineTokens(item: Tokens.ListItem): Token[] {
    return item.tokens
  }
</script>

{#snippet inlineTokens(items: Token[])}
  {#each items as token, index (index)}
    {#if token.type === 'strong'}
      <strong>{@render inlineTokens((token as Tokens.Strong).tokens)}</strong>
    {:else if token.type === 'em'}
      <em>{@render inlineTokens((token as Tokens.Em).tokens)}</em>
    {:else if token.type === 'del'}
      <del>{@render inlineTokens((token as Tokens.Del).tokens)}</del>
    {:else if token.type === 'codespan'}
      <code>{(token as Tokens.Codespan).text}</code>
    {:else if token.type === 'br'}
      <br />
    {:else if token.type === 'link'}
      {@const link = token as Tokens.Link}
      {@const href = safeHref(link.href)}
      {#if href && onlink}
        <button type="button" class="md-link inline-link" onclick={() => onlink?.(href)}>
          {@render inlineTokens(link.tokens)}
        </button>
      {:else}
        <span class="md-link">{@render inlineTokens(link.tokens)}</span>
      {/if}
    {:else if token.type === 'image'}
      <span class="md-image">{(token as Tokens.Image).text}</span>
    {:else if token.type === 'escape' || token.type === 'text' || token.type === 'html'}
      {(token as Tokens.Text).text}
    {:else if 'tokens' in token && Array.isArray(token.tokens)}
      {@render inlineTokens(token.tokens as Token[])}
    {:else if 'text' in token && typeof token.text === 'string'}
      {token.text}
    {/if}
  {/each}
{/snippet}

{#snippet blockTokens(items: Token[])}
  {#each items as token, index (index)}
    {#if token.type === 'space' || token.type === 'def'}
      <!-- 空白与链接定义不渲染 -->
    {:else if token.type === 'heading'}
      {@const heading = token as Tokens.Heading}
      {#if heading.depth <= 1}
        <h2>{@render inlineTokens(heading.tokens)}</h2>
      {:else if heading.depth === 2}
        <h3>{@render inlineTokens(heading.tokens)}</h3>
      {:else}
        <h4>{@render inlineTokens(heading.tokens)}</h4>
      {/if}
    {:else if token.type === 'paragraph'}
      <p>{@render inlineTokens((token as Tokens.Paragraph).tokens)}</p>
    {:else if token.type === 'text'}
      <p>{@render inlineTokens((token as Tokens.Text).tokens ?? [])}</p>
    {:else if token.type === 'list'}
      {@const list = token as Tokens.List}
      {#if list.ordered}
        <ol start={list.start || 1}>
          {#each list.items as item, itemIndex (itemIndex)}
            <li>
              {#if item.task}
                <input type="checkbox" checked={item.checked ?? false} disabled />
              {/if}
              {@render blockTokens(itemInlineTokens(item))}
            </li>
          {/each}
        </ol>
      {:else}
        <ul>
          {#each list.items as item, itemIndex (itemIndex)}
            <li>
              {#if item.task}
                <input type="checkbox" checked={item.checked ?? false} disabled />
              {/if}
              {@render blockTokens(itemInlineTokens(item))}
            </li>
          {/each}
        </ul>
      {/if}
    {:else if token.type === 'blockquote'}
      <blockquote>{@render blockTokens((token as Tokens.Blockquote).tokens)}</blockquote>
    {:else if token.type === 'code'}
      <pre><code>{(token as Tokens.Code).text}</code></pre>
    {:else if token.type === 'hr'}
      <hr />
    {:else if token.type === 'table'}
      {@const table = token as Tokens.Table}
      <div class="md-table-wrap">
        <table>
          <thead>
            <tr>
              {#each table.header as cell, cellIndex (cellIndex)}
                <th>{@render inlineTokens(cell.tokens)}</th>
              {/each}
            </tr>
          </thead>
          <tbody>
            {#each table.rows as row, rowIndex (rowIndex)}
              <tr>
                {#each row as cell, cellIndex (cellIndex)}
                  <td>{@render inlineTokens(cell.tokens)}</td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {:else if token.type === 'html'}
      <span class="md-raw">{(token as Tokens.HTML).text}</span>
    {:else if 'tokens' in token && Array.isArray(token.tokens)}
      {@render blockTokens(token.tokens as Token[])}
    {:else if 'text' in token && typeof token.text === 'string'}
      <p>{token.text}</p>
    {/if}
  {/each}
{/snippet}

<div class="md">
  {@render blockTokens(tokens)}
</div>

<style>
  .md {
    display: flex;
    flex-direction: column;
    gap: 11px;
    min-width: 0;
    font-size: 12px;
    line-height: 1.7;
    color: var(--ink);
    overflow-wrap: anywhere;
  }
  .md p {
    margin: 0;
    font-size: 12px;
    line-height: 1.75;
    color: var(--ink);
  }
  .md h2,
  .md h3,
  .md h4 {
    margin: 5px 0 -2px;
    font-family: var(--font-code);
    font-size: 9px;
    font-weight: 600;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--color-on-surface-variant);
  }
  .md h2 {
    font-family: var(--font-display);
    font-size: 14px;
  }
  .md ul,
  .md ol {
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 9px;
  }
  .md ul {
    list-style: none;
  }
  .md ol {
    padding-left: 18px;
  }
  .md li {
    font-size: 11.5px;
    line-height: 1.65;
    color: var(--ink);
  }
  .md ul > li {
    position: relative;
    padding-left: 13px;
  }
  .md ul > li::before {
    content: '';
    position: absolute;
    left: 0;
    top: 7px;
    width: 4px;
    height: 4px;
    border-radius: 50%;
    background: var(--accent);
  }
  .md li > p {
    display: inline;
    font-size: inherit;
    line-height: inherit;
    color: inherit;
  }
  .md li > ul,
  .md li > ol {
    margin-top: 6px;
  }
  .md strong {
    font-weight: 650;
    color: var(--ink-strong);
  }
  .md em {
    font-style: italic;
  }
  .md del {
    opacity: 0.65;
  }
  .md code {
    padding: 1px 5px;
    border-radius: 4px;
    background: color-mix(in oklab, var(--accent) 10%, transparent);
    font-family: var(--font-code);
    font-size: 0.92em;
  }
  .md pre {
    margin: 0;
    padding: 10px 12px;
    overflow-x: auto;
    border-radius: var(--radius-control);
    background: var(--paper-deep);
  }
  .md pre code {
    padding: 0;
    background: none;
  }
  .md blockquote {
    margin: 0;
    padding-left: 10px;
    border-left: 2px solid var(--rule);
    color: var(--color-on-surface-variant);
  }
  .md hr {
    width: 100%;
    margin: 2px 0;
    border: 0;
    border-top: 1px solid var(--rule);
  }
  .md .md-link {
    color: var(--accent-deep);
    font: inherit;
    text-decoration: underline;
    text-decoration-thickness: 1px;
    text-underline-offset: 2px;
  }
  .md .inline-link {
    display: inline;
    padding: 0;
    border: 0;
    background: none;
    cursor: pointer;
  }
  .md .md-image,
  .md .md-raw {
    font-family: var(--font-code);
    font-size: 0.92em;
    color: var(--color-on-surface-variant);
  }
  .md .md-table-wrap {
    overflow-x: auto;
  }
  .md table {
    width: 100%;
    border-collapse: collapse;
    font-size: 11px;
  }
  .md th,
  .md td {
    padding: 5px 8px;
    border: 1px solid var(--rule);
    text-align: left;
    vertical-align: top;
  }
  .md th {
    font-weight: 600;
    color: var(--ink-strong);
    background: var(--paper-deep);
  }
</style>
