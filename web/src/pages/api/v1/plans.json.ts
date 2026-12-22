import type { APIRoute } from 'astro'
import { catalog } from '../../../lib/catalog'
import { readRelease } from '../../../lib/release'

export const GET: APIRoute = () => Response.json(catalog(readRelease()))
