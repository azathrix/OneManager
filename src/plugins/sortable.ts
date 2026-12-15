import { ref } from 'vue'

export function moveTo<T>(items: T[], from: number, to: number) {
  if (from < 0 || to < 0 || from >= items.length || to >= items.length || from === to) return
  const reordered = [...items]
  const [item] = reordered.splice(from, 1)
  reordered.splice(to, 0, item)
  return reordered
}

export function useSortable(move: (source: string, target: string) => void) {
  const source = ref('')
  const target = ref('')

  function finish() {
    source.value = ''
    target.value = ''
  }

  function start(event: DragEvent, id: string) {
    if (!event.dataTransfer) return
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('text/plain', id)
    const row = (event.currentTarget as HTMLElement).parentElement
    if (row) event.dataTransfer.setDragImage(row, 12, 16)
    source.value = id
  }

  function over(event: DragEvent, id: string) {
    if (!source.value) return
    event.preventDefault()
    if (event.dataTransfer) event.dataTransfer.dropEffect = 'move'
    target.value = id === source.value ? '' : id
  }

  function drop(event: DragEvent, id: string) {
    if (!source.value) return
    event.preventDefault()
    const dragged = source.value
    finish()
    if (dragged !== id) move(dragged, id)
  }

  return { source, target, start, over, drop, finish }
}
