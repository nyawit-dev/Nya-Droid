package java.util;

/** Minimal map with linear-search semantics (correct behavior, no
 *  hashing performance yet — Fase 2 scope). */
public class HashMap<K, V> {
    private Object[] keys;
    private Object[] vals;
    private int size;

    public HashMap() {
        this.keys = new Object[16];
        this.vals = new Object[16];
    }

    private void ensure() {
        if (size < keys.length) {
            return;
        }
        Object[] nk = new Object[keys.length * 2];
        Object[] nv = new Object[vals.length * 2];
        System.arraycopy(keys, 0, nk, 0, size);
        System.arraycopy(vals, 0, nv, 0, size);
        keys = nk;
        vals = nv;
    }

    private int find(Object k) {
        for (int i = 0; i < size; i++) {
            if (Objects.equals(keys[i], k)) {
                return i;
            }
        }
        return -1;
    }

    @SuppressWarnings("unchecked")
    public V put(K k, V v) {
        int i = find(k);
        if (i >= 0) {
            Object old = vals[i];
            vals[i] = v;
            return (V) old;
        }
        ensure();
        keys[size] = k;
        vals[size] = v;
        size++;
        return null;
    }

    @SuppressWarnings("unchecked")
    public V get(Object k) {
        int i = find(k);
        return i >= 0 ? (V) vals[i] : null;
    }

    public boolean containsKey(Object k) {
        return find(k) >= 0;
    }

    @SuppressWarnings("unchecked")
    public V remove(Object k) {
        int i = find(k);
        if (i < 0) {
            return null;
        }
        Object old = vals[i];
        int moved = size - i - 1;
        if (moved > 0) {
            System.arraycopy(keys, i + 1, keys, i, moved);
            System.arraycopy(vals, i + 1, vals, i, moved);
        }
        size--;
        keys[size] = null;
        vals[size] = null;
        return (V) old;
    }

    public int size() {
        return size;
    }

    public boolean isEmpty() {
        return size == 0;
    }

    public void clear() {
        size = 0;
    }
}
