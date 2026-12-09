<template>
  <div class="loginPage">
    <!-- 顶部标题栏（设计稿 258:11716：1920×84） -->
    <header class="loginPage__header">
      <div class="loginPage__head-text">Log in page</div>
    </header>

    <!-- 装饰图形（设计稿 258:11706 Group 427319897，含模糊光晕，导出为透明 PNG） -->
    <img class="loginPage__decor" src="@/assets/images/login-decor.png" alt="" aria-hidden="true" />

    <!-- 登录卡片（设计稿 268:12625：324×340 @ x=1462, y=370） -->
    <section ref="loginFormContainer" class="loginPage__form">
      <div class="loginPage__card">
        <div class="loginPage__title-row">
          <!-- 与首页卡片标题旁的装饰标记同源（module-title.svg，平行四边形 #005EE8） -->
          <img
            class="loginPage__title-mark"
            src="@/assets/images/home-topology/module-title.svg"
            alt=""
            aria-hidden="true"
          />
          <h1 class="loginPage__title">Login</h1>
        </div>

        <el-form
          ref="formRef"
          :model="form"
          :rules="formRules"
          class="loginPage__form-panel"
          @keyup.enter="handleLogin(formRef)"
        >
          <div class="loginPage__field">
            <label class="loginPage__label" for="login-username">Username</label>
            <el-input
              id="login-username"
              v-model="form.username"
              class="loginPage__input"
              :disabled="loginLoading"
            />
          </div>

          <div class="loginPage__field">
            <label class="loginPage__label" for="login-password">Password</label>
            <el-input
              id="login-password"
              v-model="form.password"
              type="password"
              show-password
              class="loginPage__input"
              :disabled="loginLoading"
            />
          </div>

          <button
            type="button"
            class="loginPage__submit-btn"
            :disabled="loginLoading"
            @click="handleLogin(formRef)"
          >
            {{ loginLoading ? 'Logging in…' : 'Log In' }}
          </button>
        </el-form>
      </div>
    </section>
  </div>
</template>

<script setup lang="ts">
import type { FormInstance, FormRules } from 'element-plus'
import { useUserStore } from '@/stores/user'
import type { LoginParams } from '@/types/user'
import { useRouter } from 'vue-router'
import { assertValidUserRole } from '@/utils/roleGuard'

const router = useRouter()
const formRef = ref<FormInstance>()
const loginFormContainer = ref<HTMLElement | null>(null)
/**
 * 登录按钮自身的加载态。
 * 不使用 globalStore.loading：那是「全站任意请求在途」的并集，
 * 登录页任何旁路请求（验证码、跳转后的残留请求）都会让按钮异常转圈。
 */
const loginLoading = ref(false)
const form = reactive<LoginParams>({
  username: '',
  password: '',
})
const formRules = reactive<FormRules<LoginParams>>({
  username: [{ required: true, message: 'Please enter your username', trigger: 'blur' }],
  password: [{ required: true, message: 'Please enter your password', trigger: 'blur' }],
})
const userStore = useUserStore()

const handleLogin = async (formEl: FormInstance | undefined) => {
  if (!formEl || loginLoading.value) return

  // 用 await validate() 而不是回调形式：回调里的 async 异常不会被外层 catch 捕获
  let valid = false
  try {
    valid = await formEl.validate()
  } catch {
    return
  }
  if (!valid) return

  loginLoading.value = true
  try {
    const res = await userStore.login(form)
    if (!res.success) return

    const userInfo = await userStore.getUserInfo()
    if (!userInfo.success) return

    if (!assertValidUserRole(userStore.userInfo)) {
      await userStore.clearUserData()
      return
    }

    const redirect = router.currentRoute.value.query.redirect as string
    router.push({ path: redirect || '/' })
  } catch (error) {
    console.error('登录失败:', error)
  } finally {
    loginLoading.value = false
  }
}
</script>

<style lang="scss" scoped>
.loginPage {
  position: relative;
  width: 100%;
  height: 100%;
  overflow: hidden;
  /* 设计稿 258:11704 帧底色：linear-gradient(240.64deg, #04142A, #091E3C)
   * 上面叠 258:11705 的插画图（FILL 裁切）。插画本身已含底色过渡，直接铺满。 */
  background: #04142a url('../../assets/images/login-bg.png') center / cover no-repeat;

  /* ---------- 顶部标题栏（1920×84） ---------- */
  .loginPage__header {
    position: relative;
    z-index: 2;
    display: flex;
    align-items: center;
    height: 0.84rem;
    padding: 0 0.3rem;
    /* 设计稿 258:11717：fill #0D2547，边框 #C7C7C74D，
     * 内阴影 inset 0 -4px 16px #0035A240 */
    background: #0d2547;
    border-bottom: 0.01rem solid rgba(199, 199, 199, 0.3);
    box-shadow: inset 0 -0.04rem 0.16rem rgba(0, 53, 162, 0.25);
  }

  /* 设计稿 258:11720：Montserrat SemiBold 30 / line-height 150% / #FFFFFF */
  .loginPage__head-text {
    font-family: 'Montserrat', var(--vt-font-family-base);
    font-size: 0.3rem;
    font-weight: 600;
    line-height: 1.5;
    color: #ffffff;
  }

  /* ---------- 装饰图形 ----------
   * 设计稿 258:11706 的 4 个元素（#3AA8FF 描边 + 内白光 + 双层投影，
   * 以及 3 个 layerBlur 60 的黑色光晕）无法用纯 CSS 还原，
   * 因此导出为透明 PNG。导出边界 546×406 含模糊溢出，
   * 按设计稿坐标 (632, 406) 反推偏移使其对位。 */
  .loginPage__decor {
    position: absolute;
    /* 546 宽 vs 设计 450 宽：左右各溢出 48 → left 632-48 = 584 */
    left: 5.84rem;
    /* 406 高 vs 设计 302 高：上下各溢出 52 → top 406-52 = 354 */
    top: 3.54rem;
    width: 5.46rem;
    height: 4.06rem;
    pointer-events: none;
    user-select: none;
  }

  /* ---------- 登录卡片 ----------
   * 设计稿 268:12625：324×340 @ (1462, 370)
   * 内边距：标题 y=390（距顶 20）、左 1482（距左 20）、
   * 表单左 1504（距左 42）、底部按钮 y=638+32=670（距底 40） */
  .loginPage__form {
    position: absolute;
    top: 3.7rem;
    left: 14.62rem;
    z-index: 3;
    width: 3.24rem;
    height: 3.4rem;
  }

  .loginPage__card {
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
    padding: 0.2rem 0.22rem 0.4rem;
    /* 设计稿 268:12626 fill：linear-gradient(90deg, #0035A208, #04142A00) */
    background: linear-gradient(90deg, rgba(0, 53, 162, 0.03) 0%, rgba(4, 20, 42, 0) 100%);
    /* 设计稿 stroke：linear-gradient(90deg, #C7C7C766, #0035A294) */
    border: 0.01rem solid transparent;
    border-image: linear-gradient(
        90deg,
        rgba(199, 199, 199, 0.4) 0%,
        rgba(0, 53, 162, 0.58) 100%
      )
      1;
    /* 设计稿 effect：INNER_SHADOW #FFFFFF29 offset(0,0) radius 16 */
    box-shadow: inset 0 0 0.16rem rgba(255, 255, 255, 0.16);
  }

  /* 标题行：平行四边形标记 19.23×20 + Login */
  .loginPage__title-row {
    display: flex;
    align-items: center;
    gap: 0.02rem;
    height: 0.2rem;
    margin-bottom: 0.4rem;
  }

  .loginPage__title-mark {
    flex-shrink: 0;
    width: 0.1923rem;
    height: 0.2rem;
    display: block;
  }

  /* 设计稿 268:12628：Arimo Bold 18 / line-height 100% / #F5F7FF */
  .loginPage__title {
    margin: 0;
    font-family: var(--vt-font-family-base);
    font-size: 0.18rem;
    font-weight: 700;
    line-height: 1;
    color: #f5f7ff;
  }

  /* ---------- 表单 ---------- */
  .loginPage__form-panel {
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
  }

  /* 设计稿字段组：标签 y=450、输入框 y=482（间距 32-22=10） */
  .loginPage__field {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
  }

  /* 设计稿 268:12633：Arimo Regular 14 / 22 / #FFFFFF */
  .loginPage__label {
    font-family: var(--vt-font-family-base);
    font-size: 0.14rem;
    font-weight: 400;
    line-height: 0.22rem;
    color: #ffffff;
  }

  /* 设计稿 268:12631 fill #0D2547 / stroke 渐变 / BACKGROUND_BLUR 10 */
  .loginPage__input {
    width: 100%;

    :deep(.el-input__wrapper) {
      height: 0.32rem;
      padding: 0 0.12rem;
      background: #0d2547;
      border-radius: 0;
      box-shadow: none;
      backdrop-filter: blur(0.1rem);
    }

    &.is-disabled :deep(.el-input__wrapper) {
      background: var(--vt-control-disabled-bg);
    }

    :deep(.el-input__inner) {
      height: 0.3rem;
      font-family: var(--vt-font-family-base);
      font-size: 0.14rem;
      color: #ffffff;

      &::placeholder {
        color: rgba(255, 255, 255, 0.4);
      }
    }
  }

  /* 设计稿 268:12637：240×32，fill #005EE8，pading 5/16，文字 14/22 白色 */
  .loginPage__submit-btn {
    width: 100%;
    height: 0.32rem;
    margin-top: 0.4rem;
    padding: 0.05rem 0.16rem;
    border: 0;
    border-radius: 0;
    background: #005ee8;
    color: #ffffff;
    font-family: var(--vt-font-family-base);
    font-size: 0.14rem;
    font-weight: 400;
    line-height: 0.22rem;
    cursor: pointer;
    transition: background-color 0.15s ease;

    &:hover:not(:disabled) {
      background: #1267ed;
    }

    &:disabled {
      opacity: 0.6;
      cursor: not-allowed;
    }
  }
}
</style>
