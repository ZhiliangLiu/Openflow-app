<template>
  <div class="about">
    <div class="brand">
      <div class="brandMark"><img class="brandLogo" :src="logoUrl" alt="Openflow Logo" /></div>
      <div class="brandInfo">
        <h3>Openflow</h3>
        <div class="brandMeta">
          <span v-if="version">v{{ version }}</span>
          <el-tag type="info" size="small" round>Desktop</el-tag>
        </div>
      </div>
    </div>

    <el-card class="infoCard repositoryCard" shadow="never">
      <a class="repositoryLink" :href="repositoryUrl" target="_blank" rel="noopener noreferrer" aria-label="GitHub 仓库">
        <icon-brand-github class="repositoryIcon" :size="22" aria-hidden="true" />
        <div class="repositoryInfo">
          <span class="repositoryTitle">GitHub 仓库</span>
        </div>
        <icon-external-link class="externalIcon" :size="16" aria-hidden="true" />
      </a>
    </el-card>

    <el-card class="infoCard" shadow="never">
      <div class="license">
        <icon-license :size="20" aria-hidden="true" />
        <span>MIT License</span>
      </div>
    </el-card>
  </div>
</template>

<script setup lang="ts">
import logoUrl from "@openflow/assets/logo.svg";

const repositoryUrl = "https://github.com/ZhiliangLiu/Openflow-app";
const version = import.meta.env.appVersion;
</script>

<style lang="scss" scoped>
.about {
  display: grid;
  gap: 16px;
  padding: 0 4px 24px;

  .brand {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 18px;
    border: 1px solid var(--el-border-color-light);
    border-radius: var(--ui-radius-large);
    background: var(--el-fill-color-extra-light);

    .brandMark {
      display: grid;
      place-items: center;
      flex-shrink: 0;
      width: 48px;
      height: 48px;
      border-radius: var(--ui-radius);
      background: var(--el-fill-color-light);

      .brandLogo {
        width: 34px;
        height: 34px;
        object-fit: contain;

        .dark & { filter: invert(1); }
      }
    }

    .brandInfo {
      min-width: 0;

      h3 { margin: 0; font-size: 15px; font-weight: 600; }
      .brandMeta { display: flex; align-items: center; gap: 8px; margin-top: 6px; color: var(--el-text-color-secondary); font-size: 12px; }
    }
  }

  .infoCard {
    margin: 0;
    border-radius: var(--ui-radius-large);

    .repositoryLink {
      display: flex;
      align-items: center;
      gap: 12px;
      color: var(--el-text-color-primary);
      text-decoration: none;

      .repositoryIcon { flex-shrink: 0; }
      .repositoryInfo { flex: 1; min-width: 0; }
      .repositoryTitle { font-size: 14px; font-weight: 500; }
      .externalIcon { flex-shrink: 0; color: var(--el-text-color-secondary); }
    }

    .license {
      display: flex;
      align-items: center;
      gap: 10px;
      color: var(--el-text-color-regular);
      font-size: 14px;
    }
  }
}
</style>
