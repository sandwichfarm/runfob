import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import sharp from 'sharp'
import { description, origin, platforms, readBlogUrl, repository, title } from '../src/lib/product.ts'
import { readRelease } from '../src/lib/release.ts'

const html = readFileSync('dist/index.html', 'utf8')
const markdown = readFileSync('dist/index.md', 'utf8')

test('description, install commands and guides are present in static HTML and Markdown', () => {
  for (const copy of [html, markdown]) {
    for (const phrase of [title, description, repository, ...platforms.map(platform => platform.command)]) {
      assert(copy.includes(phrase), phrase)
    }
    if (!readBlogUrl()) assert.doesNotMatch(copy, /\.invalid|localhost|127\.0\.0\.1|\/blog\//)
  }
  assert(markdown.includes(origin + '/docs/install.md'))
  assert(html.includes('type="text/markdown" href="' + origin + '/index.md"'))
  assert(html.includes('rel="canonical" href="' + origin + '/"'))
  assert(html.includes('property="og:image" content="' + origin + '/social.png"'))
  assert(html.includes('name="twitter:card" content="summary_large_image"'))
  assert(html.includes('href="/docs/"'))
  assert(html.includes('href="/docs/webusb.html"'))
})

test('the blog is absent by default and has the same URL in HTML and Markdown when configured', () => {
  const blog = readBlogUrl()
  if (!blog) {
    assert.doesNotMatch(html, />Blog<\/a>/)
    assert.doesNotMatch(markdown, /\[Blog\]/)
    return
  }
  assert(html.includes('href="' + blog.replaceAll('&', '&amp;') + '">Blog</a>'))
  assert(markdown.includes('- [Blog](' + blog + ')'))
})

test('blog links require absolute HTTPS, reject credentials and protect Markdown delimiters', () => {
  assert.equal(readBlogUrl(''), undefined)
  assert.equal(readBlogUrl('https://example.org/posts/(usb)?a=1&b=2#boot'), 'https://example.org/posts/%28usb%29?a=1&b=2#boot')
  for (const value of [
    'https://', '/post', '//example.org/post', 'http://example.org/', 'javascript:alert(1)',
    'https:example.org', 'https:///example.org', 'https://example.org/\npost',
    'https://user@example.org', 'https://:password@example.org', 'https://@example.org',
    'https://user:password@example.org/', 'https://example.org\\other'
  ]) assert.throws(() => readBlogUrl(value), /RUNFOB_BLOG_URL/)
})

test('structured application metadata uses an actual version only when a release was supplied', () => {
  const json = html.match(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/)
  const schema = JSON.parse(json[1])
  assert.equal(schema['@type'], 'SoftwareApplication')
  assert.equal(schema.name, 'runfob')
  assert.equal(schema.softwareVersion, readRelease()?.version)
  assert.equal(schema.url, origin + '/')
  assert.equal(schema.image, origin + '/social.png')
  assert.equal(schema.sameAs, repository)
  assert.equal(schema.softwareHelp.url, origin + '/docs/')
  assert.equal(schema.aggregateRating, undefined)
})

test('share art, responsive hero, icons and local font licenses ship with the website', async () => {
  const dimensions = async path => {
    const { width, height } = await sharp(path).metadata()
    return [width, height]
  }
  assert.deepEqual(await dimensions('dist/social.png'), [1200, 630])
  assert.deepEqual(await dimensions('dist/apple-touch-icon.png'), [180, 180])
  assert.match(readFileSync('dist/brand/runfob.svg', 'utf8'), /runfob/)
  for (const font of ['ibm-plex-mono', 'ibm-plex-sans', 'space-grotesk']) {
    assert.match(readFileSync('dist/licenses/' + font + '.txt', 'utf8'), /OPEN FONT LICENSE/i)
  }
  const assets = readdirSync('dist/_astro')
  const variants = await Promise.all(assets.filter(name => name.endsWith('.webp'))
    .map(name => dimensions('dist/_astro/' + name)))
  assert.deepEqual(variants.map(([width]) => width).sort((a, b) => a - b), [192, 320, 480, 640, 960, 1254])
  assert.equal(assets.filter(name => name.endsWith('.woff2')).length, 3)
})
