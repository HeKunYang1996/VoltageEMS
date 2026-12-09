<template>
  <div class="main-layout" :class="{ 'main-layout--home': isHomePage }">
    <div class="main-layout__left">
      <!-- 侧边导航栏 -->
      <Sidebar />
    </div>
    <div class="main-layout__right" :class="{ collapse: globalStore.isCollapse }">
      <!-- 头部 -->
      <Header />
      <!-- 主内容区域 -->
      <main
        class="main-layout__content"
        :class="{
          collapse: globalStore.isCollapse,
          'main-layout__content--main': !isHomePage,
        }"
      >
        <router-view />
      </main>
    </div>
  </div>
</template>

<script setup lang="ts">
import Sidebar from './Sidebar.vue'
import Header from './Header.vue'
import { useGlobalStore } from '@/stores/global'
const route = useRoute()
const isHomePage = computed(() => route.name === 'home')

const globalStore = useGlobalStore()
</script>

<style lang="scss" scoped>
.main-layout {
  height: 100%;
  width: 100%;
  display: flex;
  background: var(--vt-bg-app);

  // z-index: -99;
  .main-layout__left {
    z-index: 99;
  }

  .main-layout__right {
    transition: width 0.3s ease-in-out;
    width: calc(100% - var(--vt-nav-width));
    height: 100%;
    min-width: 0;
    min-height: 0;

    // z-index: 99;
    &.collapse {
      width: calc(100% - var(--vt-nav-collapsed-width));
    }

    .main-layout__content {
      padding: 0.2rem;
      height: calc(100% - var(--vt-chrome-header-height));
      width: 100%;
      min-width: 0;
      min-height: 0;
      box-sizing: border-box;

      &--main {
        background: var(--vt-bg-main);
      }
    }
  }

  :deep(.sidebar) {
    background: var(--vt-chrome-bg);
    border-color: var(--vt-chrome-border);
    border-image: none;
    box-shadow: var(--vt-chrome-sidebar-shadow);
  }

  :deep(.sidebar__nav > .el-menu > .el-menu-item.is-active),
  :deep(.sidebar__nav > .el-menu > .el-sub-menu.is-active > .el-sub-menu__title) {
    background: var(--vt-nav-active-bg);
    box-shadow: var(--vt-nav-active-border);
    clip-path: var(--vt-nav-active-shape);
  }

  :deep(.header) {
    background: var(--vt-chrome-bg);
    border-bottom-color: var(--vt-chrome-border);
    box-shadow: var(--vt-chrome-header-shadow);
  }

  :deep(.header .header__left .header__left-status) {
    background: var(--vt-badge-online-bg);
    border-color: var(--vt-badge-online-border);
  }
}
.main-layout--home .main-layout__content {
  background: var(--vt-bg-home) center / 100% 100% no-repeat;
}
</style>
