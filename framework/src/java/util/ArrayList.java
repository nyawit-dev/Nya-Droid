package java.util;

/** Minimal array-backed list (Fase 2 scope: index-based access only;
 *  Iterable/Iterator support arrives with the UI phase). */
public class ArrayList<E> {
    private Object[] elementData;
    private int size;

    public ArrayList() {
        this.elementData = new Object[10];
    }

    public ArrayList(int capacity) {
        this.elementData = new Object[capacity];
    }

    private void ensure(int min) {
        if (min > elementData.length) {
            Object[] next = new Object[Math.max(min, elementData.length * 2)];
            System.arraycopy(elementData, 0, next, 0, size);
            elementData = next;
        }
    }

    public boolean add(E e) {
        ensure(size + 1);
        elementData[size++] = e;
        return true;
    }

    @SuppressWarnings("unchecked")
    public E get(int index) {
        if (index < 0 || index >= size) {
            throw new IndexOutOfBoundsException("Index " + index + ", Size " + size);
        }
        return (E) elementData[index];
    }

    @SuppressWarnings("unchecked")
    public E set(int index, E e) {
        Object old = elementData[index];
        elementData[index] = e;
        return (E) old;
    }

    @SuppressWarnings("unchecked")
    public E remove(int index) {
        Object old = elementData[index];
        int moved = size - index - 1;
        if (moved > 0) {
            System.arraycopy(elementData, index + 1, elementData, index, moved);
        }
        elementData[--size] = null;
        return (E) old;
    }

    public int size() {
        return size;
    }

    public boolean isEmpty() {
        return size == 0;
    }

    public boolean contains(Object o) {
        for (int i = 0; i < size; i++) {
            if (Objects.equals(elementData[i], o)) {
                return true;
            }
        }
        return false;
    }

    public boolean remove(Object o) {
        for (int i = 0; i < size; i++) {
            if (Objects.equals(elementData[i], o)) {
                remove(i);
                return true;
            }
        }
        return false;
    }

    public void clear() {
        for (int i = 0; i < size; i++) {
            elementData[i] = null;
        }
        size = 0;
    }
}
