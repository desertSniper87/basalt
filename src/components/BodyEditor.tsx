import { useEffect } from 'react'
import { mergeAttributes } from '@tiptap/core'
import CodeBlock from '@tiptap/extension-code-block'
import {
  EditorContent,
  NodeViewContent,
  NodeViewWrapper,
  ReactNodeViewRenderer,
  useEditor,
  type NodeViewProps,
} from '@tiptap/react'
import Link from '@tiptap/extension-link'
import StarterKit from '@tiptap/starter-kit'

function DataviewCodeBlockView(props: NodeViewProps) {
  const language = typeof props.node.attrs.language === 'string' ? props.node.attrs.language : 'dataview'
  const isDataview = language === 'dataview' || language === 'dataviewjs'

  if (!isDataview) {
    return (
      <NodeViewWrapper as="pre" className="wysiwyg-codeblock-node">
        <code className="wysiwyg-codeblock-code">
          <NodeViewContent className="wysiwyg-codeblock-content" />
        </code>
      </NodeViewWrapper>
    )
  }

  return (
    <NodeViewWrapper className="dataview-node" data-language={language}>
      <div className="dataview-node-header" contentEditable={false}>
        <span className="dataview-node-badge">{language}</span>
        <span>{language === 'dataviewjs' ? 'JavaScript query block' : 'Live query block'}</span>
      </div>
      <div className="dataview-node-body">
        <NodeViewContent className="dataview-node-content" />
      </div>
    </NodeViewWrapper>
  )
}

const MarkdownCodeBlock = CodeBlock.extend({
  addAttributes() {
    return {
      ...this.parent?.(),
      language: {
        default: null,
        parseHTML: (element) => {
          const codeElement = element.querySelector('code')
          return codeElement?.getAttribute('data-language') ?? null
        },
        renderHTML: () => ({}),
      },
    }
  },
  renderHTML({ HTMLAttributes, node }) {
    const language = typeof node.attrs.language === 'string' ? node.attrs.language : null
    const restAttributes = { ...HTMLAttributes }
    delete restAttributes.language
    const isDataview = language === 'dataview' || language === 'dataviewjs'
    return [
      'pre',
      mergeAttributes(
        this.options.HTMLAttributes,
        restAttributes,
        isDataview ? { 'data-dataview-block': language } : {},
      ),
      [
        'code',
        language ? { 'data-language': language } : {},
        0,
      ],
    ]
  },
  addNodeView() {
    return ReactNodeViewRenderer(DataviewCodeBlockView)
  },
})

function escapeHtml(value: string): string {
  return value
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;')
}

function renderInlineMarkdown(value: string): string {
  let html = escapeHtml(value)
  html = html.replace(/(!?)\[\[([^\]|]+(?:[#^][^\]|]+)?)(?:\|([^\]]+))?\]\]/g, (_match, embedPrefix: string, target: string, label?: string) => {
    const scheme = embedPrefix ? 'embedlink:' : 'wikilink:'
    const href = `${scheme}${encodeURIComponent(target)}`
    return `<a href="${href}">${escapeHtml(label || target)}</a>`
  })
  html = html.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2">$1</a>')
  html = html.replace(/`([^`]+)`/g, '<code>$1</code>')
  html = html.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
  html = html.replace(/__([^_]+)__/g, '<strong>$1</strong>')
  html = html.replace(/(^|[^*])\*([^*\n]+)\*(?!\*)/g, '$1<em>$2</em>')
  html = html.replace(/(^|[^_])_([^_\n]+)_(?!_)/g, '$1<em>$2</em>')
  html = html.replace(/~~([^~]+)~~/g, '<s>$1</s>')
  return html
}

function renderParagraph(lines: string[]): string {
  return `<p>${lines.map((line) => renderInlineMarkdown(line)).join('<br />')}</p>`
}

function markdownBodyToHtml(body: string): string {
  const trimmed = body.trimEnd()
  if (!trimmed.trim()) {
    return '<p></p>'
  }

  const lines = trimmed.split('\n')
  const blocks: string[] = []
  let index = 0

  while (index < lines.length) {
    const line = lines[index]
    const trimmedLine = line.trim()

    if (!trimmedLine) {
      index += 1
      continue
    }

    if (trimmedLine.startsWith('```')) {
      const language = trimmedLine.slice(3).trim()
      const codeLines: string[] = []
      index += 1
      while (index < lines.length && !lines[index].trim().startsWith('```')) {
        codeLines.push(lines[index])
        index += 1
      }
      if (index < lines.length) {
        index += 1
      }
      const languageAttribute = language ? ` data-language="${escapeHtml(language)}"` : ''
      blocks.push(`<pre><code${languageAttribute}>${escapeHtml(codeLines.join('\n'))}</code></pre>`)
      continue
    }

    if (/^#{1,6}\s+/.test(trimmedLine)) {
      const [, hashes, content] = trimmedLine.match(/^(#{1,6})\s+(.*)$/) ?? []
      const level = hashes?.length ?? 1
      blocks.push(`<h${level}>${renderInlineMarkdown(content ?? '')}</h${level}>`)
      index += 1
      continue
    }

    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmedLine)) {
      blocks.push('<hr />')
      index += 1
      continue
    }

    if (/^>\s?/.test(trimmedLine)) {
      const quoteLines: string[] = []
      while (index < lines.length && /^>\s?/.test(lines[index].trim())) {
        quoteLines.push(lines[index].trim().replace(/^>\s?/, ''))
        index += 1
      }
      blocks.push(`<blockquote>${renderParagraph(quoteLines)}</blockquote>`)
      continue
    }

    if (/^(-|\*|\+)\s+/.test(trimmedLine)) {
      const items: string[] = []
      while (index < lines.length && /^(-|\*|\+)\s+/.test(lines[index].trim())) {
        items.push(lines[index].trim().replace(/^(-|\*|\+)\s+/, ''))
        index += 1
      }
      blocks.push(`<ul>${items.map((item) => `<li><p>${renderInlineMarkdown(item)}</p></li>`).join('')}</ul>`)
      continue
    }

    if (/^\d+\.\s+/.test(trimmedLine)) {
      const items: string[] = []
      while (index < lines.length && /^\d+\.\s+/.test(lines[index].trim())) {
        items.push(lines[index].trim().replace(/^\d+\.\s+/, ''))
        index += 1
      }
      blocks.push(`<ol>${items.map((item) => `<li><p>${renderInlineMarkdown(item)}</p></li>`).join('')}</ol>`)
      continue
    }

    const paragraphLines = [line]
    index += 1
    while (index < lines.length) {
      const nextLine = lines[index]
      const nextTrimmed = nextLine.trim()
      if (
        !nextTrimmed ||
        nextTrimmed.startsWith('```') ||
        /^#{1,6}\s+/.test(nextTrimmed) ||
        /^>\s?/.test(nextTrimmed) ||
        /^(-|\*|\+)\s+/.test(nextTrimmed) ||
        /^\d+\.\s+/.test(nextTrimmed) ||
        /^(-{3,}|\*{3,}|_{3,})$/.test(nextTrimmed)
      ) {
        break
      }
      paragraphLines.push(nextLine)
      index += 1
    }
    blocks.push(renderParagraph(paragraphLines))
  }

  return blocks.join('')
}

type RichNode = {
  type?: string
  attrs?: Record<string, unknown>
  content?: RichNode[]
  text?: string
  marks?: Array<{
    type?: string
    attrs?: Record<string, unknown>
  }>
}

function applyInlineMarks(text: string, marks: RichNode['marks']): string {
  return (marks ?? []).reduce((current, mark) => {
    switch (mark.type) {
      case 'link': {
        const href = typeof mark.attrs?.href === 'string' ? mark.attrs.href : null
        if (href?.startsWith('wikilink:') || href?.startsWith('embedlink:')) {
          const isEmbed = href.startsWith('embedlink:')
          const prefix = isEmbed ? '!' : ''
          const target = decodeURIComponent(href.slice((isEmbed ? 'embedlink:' : 'wikilink:').length))
          return current === target
            ? `${prefix}[[${target}]]`
            : `${prefix}[[${target}|${current}]]`
        }
        return href ? `[${current}](${href})` : current
      }
      case 'bold':
        return `**${current}**`
      case 'italic':
        return `*${current}*`
      case 'strike':
        return `~~${current}~~`
      case 'code':
        return `\`${current}\``
      default:
        return current
    }
  }, text)
}

function serializeInline(node: RichNode | undefined): string {
  if (!node) {
    return ''
  }
  if (node.type === 'hardBreak') {
    return '\n'
  }
  if (typeof node.text === 'string') {
    return applyInlineMarks(node.text, node.marks)
  }
  return (node.content ?? []).map(serializeInline).join('')
}

function indentBlock(value: string, indent: string): string {
  return value
    .split('\n')
    .map((line) => (line ? `${indent}${line}` : line))
    .join('\n')
}

function serializeNode(node: RichNode, depth = 0): string {
  const children = node.content ?? []

  switch (node.type) {
    case 'doc':
      return children.map((child) => serializeNode(child, depth)).filter(Boolean).join('\n\n')
    case 'paragraph':
      return children.map(serializeInline).join('')
    case 'heading': {
      const level = Number(node.attrs?.level ?? 1)
      return `${'#'.repeat(Math.max(1, Math.min(level, 6)))} ${children.map(serializeInline).join('')}`.trim()
    }
    case 'bulletList':
      return children.map((child) => serializeNode(child, depth)).filter(Boolean).join('\n')
    case 'orderedList':
      return children
        .map((child, index) => serializeNode({
          ...child,
          attrs: {
            ...(child.attrs ?? {}),
            orderIndex: index + 1,
          },
        }, depth))
        .filter(Boolean)
        .join('\n')
    case 'listItem': {
      const prefix = typeof node.attrs?.orderIndex === 'number'
        ? `${node.attrs.orderIndex}. `
        : `${'  '.repeat(depth)}- `
      const [firstChild, ...restChildren] = children
      const firstLine = firstChild ? serializeNode(firstChild, depth + 1) : ''
      const nestedLines = restChildren
        .map((child) => serializeNode(child, depth + 1))
        .filter(Boolean)
        .map((child) => indentBlock(child, '  '.repeat(depth + 1)))
        .join('\n')
      return `${prefix}${firstLine}${nestedLines ? `\n${nestedLines}` : ''}`.trimEnd()
    }
    case 'blockquote':
      return children
        .map((child) => serializeNode(child, depth))
        .filter(Boolean)
        .map((line) => line.split('\n').map((part) => `> ${part}`).join('\n'))
        .join('\n')
    case 'codeBlock':
      return `\`\`\`${typeof node.attrs?.language === 'string' ? node.attrs.language : ''}\n${children.map(serializeInline).join('')}\n\`\`\``
    case 'horizontalRule':
      return '---'
    default:
      return children.map((child) => serializeInline(child)).filter(Boolean).join('')
  }
}

function richDocumentToMarkdown(document: RichNode | null | undefined): string {
  if (!document) {
    return ''
  }
  return serializeNode(document).trimEnd()
}

export function BodyEditor(props: {
  body: string
  onChange: (body: string) => void
  onNavigateVaultLink?: (target: string, kind: 'wikilink' | 'embed') => void
}) {
  const editor = useEditor({
    extensions: [
      StarterKit.configure({
        codeBlock: false,
      }),
      MarkdownCodeBlock,
      Link.configure({
        openOnClick: false,
        autolink: true,
        defaultProtocol: 'https',
      }),
    ],
    content: markdownBodyToHtml(props.body),
    immediatelyRender: false,
    editorProps: {
      attributes: {
        class: 'wysiwyg-editor-content',
      },
      handleClick: (_view, _pos, event) => {
        const target = event.target
        if (!(target instanceof HTMLElement)) {
          return false
        }
        const link = target.closest('a[href]')
        const href = link?.getAttribute('href')
        if (!href) {
          return false
        }
        if (href.startsWith('wikilink:') || href.startsWith('embedlink:')) {
          event.preventDefault()
          props.onNavigateVaultLink?.(
            decodeURIComponent(href.slice((href.startsWith('embedlink:') ? 'embedlink:' : 'wikilink:').length)),
            href.startsWith('embedlink:') ? 'embed' : 'wikilink',
          )
          return true
        }
        return false
      },
    },
    onUpdate: ({ editor: nextEditor }) => {
      const nextBody = richDocumentToMarkdown(nextEditor.getJSON())
      if (nextBody !== props.body) {
        props.onChange(nextBody)
      }
    },
  })

  useEffect(() => {
    if (!editor) {
      return
    }

    const currentBody = richDocumentToMarkdown(editor.getJSON())
    if (currentBody !== props.body) {
      editor.commands.setContent(markdownBodyToHtml(props.body), { emitUpdate: false })
    }
  }, [editor, props.body])

  return (
    <section className="wysiwyg-scaffold" aria-label="Rich editor">
      <div className="wysiwyg-scaffold-header">
        <span className="wysiwyg-badge">TipTap editor</span>
        <span>Rich body editing is active. Raw markdown stays available below as a fallback.</span>
      </div>
      <div className="wysiwyg-toolbar" role="toolbar" aria-label="Formatting">
        <button
          className={`wysiwyg-tool${editor?.isActive('bold') ? ' active' : ''}`}
          type="button"
          onClick={() => editor?.chain().focus().toggleBold().run()}
        >
          Bold
        </button>
        <button
          className={`wysiwyg-tool${editor?.isActive('italic') ? ' active' : ''}`}
          type="button"
          onClick={() => editor?.chain().focus().toggleItalic().run()}
        >
          Italic
        </button>
        <button
          className={`wysiwyg-tool${editor?.isActive('heading', { level: 2 }) ? ' active' : ''}`}
          type="button"
          onClick={() => editor?.chain().focus().toggleHeading({ level: 2 }).run()}
        >
          H2
        </button>
        <button
          className={`wysiwyg-tool${editor?.isActive('bulletList') ? ' active' : ''}`}
          type="button"
          onClick={() => editor?.chain().focus().toggleBulletList().run()}
        >
          List
        </button>
        <button
          className={`wysiwyg-tool${editor?.isActive('blockquote') ? ' active' : ''}`}
          type="button"
          onClick={() => editor?.chain().focus().toggleBlockquote().run()}
        >
          Quote
        </button>
        <button
          className={`wysiwyg-tool${editor?.isActive('codeBlock') ? ' active' : ''}`}
          type="button"
          onClick={() => editor?.chain().focus().toggleCodeBlock().run()}
        >
          Code
        </button>
        <button
          className={`wysiwyg-tool${editor?.isActive('link') ? ' active' : ''}`}
          type="button"
          onClick={() => {
            const previousUrl = editor?.getAttributes('link').href
            const nextUrl = window.prompt('Link URL', previousUrl || 'https://')
            if (!editor || nextUrl === null) {
              return
            }
            const trimmedUrl = nextUrl.trim()
            if (!trimmedUrl) {
              editor.chain().focus().unsetLink().run()
              return
            }
            editor.chain().focus().extendMarkRange('link').setLink({ href: trimmedUrl }).run()
          }}
        >
          Link
        </button>
      </div>
      <div className="wysiwyg-scaffold-body">
        <EditorContent editor={editor} />
      </div>
    </section>
  )
}
