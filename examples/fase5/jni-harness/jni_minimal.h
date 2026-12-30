#ifndef NYAWIT_JNI_MINIMAL_H
#define NYAWIT_JNI_MINIMAL_H

/* Clean-room minimal JNI type header (Fase 5 groundwork).
 *
 * Only the types/macros needed by the JNI_OnLoad harness are defined here,
 * written from the public JNI specification.  This is NOT the full jni.h
 * from the Android NDK and is intentionally not ABI-complete: it exists so
 * the harness .so can be compiled and exercised by the Fase 5 executor.
 */

#include <stdint.h>

typedef uint8_t jboolean;
typedef int8_t jbyte;
typedef uint16_t jchar;
typedef int16_t jshort;
typedef int32_t jint;
typedef int64_t jlong;
typedef float jfloat;
typedef double jdouble;

typedef void* jobject;
typedef jobject jclass;
typedef jobject jstring;
typedef jobject jthrowable;
typedef jobject jweak;

/* Must precede any struct that mentions them. */
typedef void* jmethodID;
typedef void* jfieldID;

#define JNIEXPORT
#define JNICALL

#define JNI_OK 0
#define JNI_ERR (-1)
#define JNI_EDETACHED (-4)
#define JNI_EVERSION (-10)
#define JNI_ENOMEM (-11)
#define JNI_EEXIST (-12)
#define JNI_EINVAL (-13)

#define JNI_VERSION_1_1 0x00010001
#define JNI_VERSION_1_2 0x00010002
#define JNI_VERSION_1_4 0x00010004
#define JNI_VERSION_1_6 0x00010006

typedef struct JNIEnv JNIEnv;
typedef struct JavaVM JavaVM;

struct JNINativeInvokeInterface {
    void* reserved0;
    void* reserved1;
    void* reserved2;
    void* reserved3_destroy;
    void* reserved4_attach;
    void* reserved5_detach;
    jint (JNICALL *GetEnv)(JavaVM*, void**, jint);
    /* remaining slots omitted; the harness only calls GetEnv */
};

struct JavaVM {
    const struct JNINativeInvokeInterface* functions;
};

struct JNINativeMethod {
    const char* name;
    const char* signature;
    void (*fnPtr)(void);
};

#endif /* NYAWIT_JNI_MINIMAL_H */