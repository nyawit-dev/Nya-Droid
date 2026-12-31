/* Clean-room JNI harness .so source (Phase 5 groundwork).
 *
 * Exports JNI_OnLoad (returns JNI_VERSION_1_6) and a native method
 * Java_NativeApp_add that adds two ints.  Compiled on Linux CI as
 * libjni_harness.so and loaded by the NDK executor test.
 */

#include <stddef.h>

#include "jni_minimal.h"

JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM* vm, void* reserved) {
    JNIEnv* env;
    if (vm == NULL || vm->functions == NULL || vm->functions->GetEnv == NULL) {
        return JNI_ERR;
    }
    if ((*vm->functions->GetEnv)(vm, (void**)&env, JNI_VERSION_1_6) != JNI_OK) {
        return JNI_ERR;
    }
    (void)env;
    (void)reserved;
    return JNI_VERSION_1_6;
}

JNIEXPORT jint JNICALL Java_NativeApp_add(JNIEnv* env, jclass cls, jint a, jint b) {
    (void)env;
    (void)cls;
    return a + b;
}

/* Plain exported function (no JNI) so the executor can prove raw native
 * execution via call_address: harness_add(20, 22) must return 42. */
int harness_add(int a, int b) {
    return a + b;
}
